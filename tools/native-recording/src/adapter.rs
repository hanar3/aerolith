//! Experimental adapter for the pinned, patched native Aeron client.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use aerolith_archive::recording::{
    BlockPoll, ImageInfo, ImageProgress, RecordingTransport, ReplayCounter, ReplayPublicationSpec,
    ReplayTransport, ReplicationClient, ReplicationCredentials,
};
use aerolith_archive::transport::OfferOutcome;
use aeron_rs::aeron::Aeron;
use aeron_rs::concurrent::atomic_buffer::AtomicBuffer;
use aeron_rs::concurrent::counters::{CountersReader, RECORD_ALLOCATED, RECORD_UNUSED};
use aeron_rs::concurrent::logbuffer::header::Header;
use aeron_rs::context::Context;
use aeron_rs::counter::Counter;
use aeron_rs::exclusive_publication::ExclusivePublication;
use aeron_rs::publication::Publication;
use aeron_rs::subscription::Subscription;
use aeron_rs::utils::errors::{AeronError, GenericError};

const BEGIN: u8 = 0x80;
const END: u8 = 0x40;

type SubscriptionHandle = Arc<Mutex<Subscription>>;
type PublicationHandle = Arc<Mutex<Publication>>;
type ReplayHandle = Arc<Mutex<ExclusivePublication>>;

pub struct NativeTransport {
    // Drop handles before the owning Aeron client.
    subscriptions: BTreeMap<i64, Option<SubscriptionHandle>>,
    publications: BTreeMap<i64, Option<PublicationHandle>>,
    replays: BTreeMap<i64, Option<ReplayHandle>>,
    counters: BTreeMap<i64, Option<Arc<Counter>>>,
    fragments: BTreeMap<(i64, i64), Vec<u8>>,
    client: Aeron,
    directory: String,
}

impl NativeTransport {
    pub fn connect(directory: String) -> io::Result<Self> {
        let mut version = [0; 4];
        File::open(Path::new(&directory).join("cnc.dat"))?.read_exact(&mut version)?;
        if u32::from_le_bytes(version) != (2 << 8) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected Aeron CnC version 0.2.0",
            ));
        }
        let mut context = Context::new();
        context.set_aeron_dir(directory.clone());
        context.set_use_conductor_agent_invoker(true);
        let client = Aeron::new(context).map_err(driver)?;
        Ok(Self {
            subscriptions: BTreeMap::new(),
            publications: BTreeMap::new(),
            replays: BTreeMap::new(),
            counters: BTreeMap::new(),
            fragments: BTreeMap::new(),
            client,
            directory,
        })
    }

    pub fn archive_id(&self) -> i64 {
        self.client.client_id()
    }

    fn subscription(&mut self, id: i64) -> io::Result<Option<SubscriptionHandle>> {
        let entry = self.subscriptions.get_mut(&id).ok_or_else(unknown)?;
        if entry.is_none() {
            match self.client.find_subscription(id) {
                Ok(handle) => *entry = Some(handle),
                Err(AeronError::SubscriptionNotReady(_)) => {}
                Err(error) => {
                    self.subscriptions.remove(&id);
                    return Err(driver(error));
                }
            }
        }
        Ok(entry.clone())
    }

    fn publication_handle(&mut self, id: i64) -> io::Result<Option<PublicationHandle>> {
        let entry = self.publications.get_mut(&id).ok_or_else(unknown)?;
        if entry.is_none() {
            match self.client.find_publication(id) {
                Ok(handle) => *entry = Some(handle),
                Err(AeronError::PublicationNotReady(_)) => {}
                Err(error) => {
                    self.publications.remove(&id);
                    return Err(driver(error));
                }
            }
        }
        Ok(entry.clone())
    }

    fn replay_handle(&mut self, id: i64) -> io::Result<Option<ReplayHandle>> {
        let entry = self.replays.get_mut(&id).ok_or_else(unknown)?;
        if entry.is_none() {
            match self.client.find_exclusive_publication(id) {
                Ok(handle) => *entry = Some(handle),
                Err(AeronError::Generic(GenericError::ExclusivePublicationNotReadyYet {
                    ..
                })) => {}
                Err(error) => {
                    self.replays.remove(&id);
                    return Err(driver(error));
                }
            }
        }
        Ok(entry.clone())
    }
}

impl RecordingTransport for NativeTransport {
    fn drive(&mut self) -> io::Result<usize> {
        let work = self.client.conductor_agent_invoker().invoke();
        if self.client.conductor_agent_invoker().is_closed() {
            return Err(io::Error::other("Aeron client conductor closed"));
        }
        Ok(work.max(0) as usize)
    }

    fn replication_client(
        &mut self,
        config: aerolith_archive::client::ClientConfig,
        credentials: ReplicationCredentials,
    ) -> Result<Box<dyn ReplicationClient>, aerolith_archive::client::ClientError> {
        let remote = Self::connect(self.directory.clone())?;
        Ok(Box::new(aerolith_archive::client::ArchiveClient::connect(
            remote,
            credentials,
            config,
        )?))
    }

    fn add_destination(&mut self, subscription: i64, channel: &str) -> io::Result<()> {
        driver_uri(channel)?;
        let handle = self
            .subscription(subscription)?
            .ok_or(io::ErrorKind::WouldBlock)?;
        lock(&handle)?
            .add_destination(channel.into())
            .map_err(driver)?;
        Ok(())
    }

    fn remove_destination(&mut self, subscription: i64, channel: &str) -> io::Result<()> {
        driver_uri(channel)?;
        let handle = self
            .subscription(subscription)?
            .ok_or(io::ErrorKind::WouldBlock)?;
        lock(&handle)?
            .remove_destination(channel.into())
            .map_err(driver)?;
        Ok(())
    }

    fn image_progress(
        &mut self,
        subscription: i64,
        image: i64,
    ) -> io::Result<Option<ImageProgress>> {
        use aeron_rs::concurrent::logbuffer::log_buffer_descriptor::{
            LOG_META_DATA_SECTION_INDEX, active_transport_count,
        };
        let Some(handle) = self.subscription(subscription)? else {
            return Ok(None);
        };
        let handle = lock(&handle)?;
        Ok(handle
            .images()
            .iter()
            .find(|entry| entry.correlation_id() == image && !entry.is_closed())
            .map(|entry| ImageProgress {
                position: entry.position(),
                active_transports: active_transport_count(
                    &entry
                        .log_buffers()
                        .atomic_buffer(LOG_META_DATA_SECTION_INDEX),
                ),
            }))
    }

    fn subscription_endpoint(&mut self, subscription: i64) -> io::Result<Option<String>> {
        let Some(handle) = self.subscription(subscription)? else {
            return Ok(None);
        };
        let status = lock(&handle)?.channel_status_id();
        let counters = self.client.counters_reader().map_err(driver)?;
        let mut endpoint = None;
        counters.for_each(|id, kind, key, _| {
            // DRIVER_LOCAL_SOCKET_ADDRESS_STATUS. The key holds status ID,
            // address length and ASCII address. ACTIVE is 1.
            if kind == 14
                && key.get::<i32>(0) == status
                && counters.counter_value(id).ok() == Some(1)
            {
                let length = key.get::<i32>(4);
                if length > 0 && length <= key.capacity() - 8 {
                    endpoint = std::str::from_utf8(key.as_sub_slice(8, length))
                        .ok()
                        .map(str::to_owned);
                }
            }
        });
        Ok(endpoint)
    }

    fn subscribe(&mut self, channel: &str, stream_id: i32) -> io::Result<i64> {
        let id = self
            .client
            .add_subscription(driver_uri(channel)?, stream_id)
            .map_err(driver)?;
        self.subscriptions.insert(id, None);
        Ok(id)
    }

    fn remove_subscription(&mut self, subscription: i64) -> io::Result<()> {
        self.fragments.retain(|&(id, _), _| id != subscription);
        if self.subscriptions.contains_key(&subscription) {
            // Lookup clears the conductor's temporary handle cache if the
            // registration completed just before this request was cancelled.
            let _handle = self.subscription(subscription)?;
            if let Some(None) = self.subscriptions.remove(&subscription) {
                self.client
                    .cancel_subscription(subscription)
                    .map_err(driver)?;
            }
        }
        Ok(())
    }

    fn images(&mut self, subscription: i64, limit: usize, out: &mut Vec<i64>) -> io::Result<bool> {
        let Some(handle) = self.subscription(subscription)? else {
            return Ok(false);
        };
        let handle = lock(&handle)?;
        for image in handle.images().iter().take(limit) {
            out.push(image.correlation_id());
        }
        self.fragments
            .retain(|&(id, image), _| id != subscription || handle.has_image(image));
        Ok(true)
    }

    fn image_info(&mut self, subscription: i64, image: i64) -> io::Result<Option<ImageInfo>> {
        let Some(handle) = self.subscription(subscription)? else {
            return Ok(None);
        };
        let handle = lock(&handle)?;
        let Some(image) = handle
            .images()
            .iter()
            .find(|entry| entry.correlation_id() == image)
        else {
            return Ok(None);
        };
        Ok(Some(ImageInfo {
            join_position: image.join_position(),
            initial_term_id: image.initial_term_id(),
            term_length: u32::try_from(image.term_buffer_length()).map_err(io::Error::other)?,
            mtu_length: u32::try_from(image.mtu_length()).map_err(io::Error::other)?,
            session_id: image.session_id(),
            source_identity: image
                .source_identity()
                .into_string()
                .map_err(io::Error::other)?,
        }))
    }

    fn poll_control(
        &mut self,
        subscription: i64,
        image: i64,
        out: &mut [u8],
    ) -> io::Result<Option<usize>> {
        let Some(handle) = self.subscription(subscription)? else {
            return Ok(None);
        };
        let mut handle = lock(&handle)?;
        let Some(index) = handle
            .images()
            .iter()
            .position(|entry| entry.correlation_id() == image)
        else {
            return Ok(None);
        };
        let Some(aeron_image) = handle.image_by_index(index) else {
            return Ok(None);
        };
        let key = (subscription, image);
        let mut complete = None;
        aeron_image.poll(
            &mut |buffer, offset, length, header: &Header| {
                let bytes = buffer.as_sub_slice(offset, length);
                let flags = header.flags();
                if flags & BEGIN != 0 {
                    self.fragments.remove(&key);
                    if bytes.len() <= out.len() {
                        if flags & END != 0 {
                            out[..bytes.len()].copy_from_slice(bytes);
                            complete = Some(bytes.len());
                        } else {
                            self.fragments.insert(key, bytes.to_vec());
                        }
                    }
                } else if let Some(partial) = self.fragments.get_mut(&key) {
                    if bytes.len() > out.len() - partial.len() {
                        self.fragments.remove(&key);
                    } else {
                        partial.extend_from_slice(bytes);
                        if flags & END != 0 {
                            out[..partial.len()].copy_from_slice(partial);
                            complete = Some(partial.len());
                            self.fragments.remove(&key);
                        }
                    }
                }
            },
            1,
        );
        Ok(complete)
    }

    fn poll_block(
        &mut self,
        subscription: i64,
        image: i64,
        limit: usize,
        consume: impl FnMut(&[u8]) -> bool,
    ) -> io::Result<BlockPoll> {
        let Some(handle) = self.subscription(subscription)? else {
            return Ok(BlockPoll::Idle);
        };
        let handle = lock(&handle)?;
        let Some(image) = handle
            .images()
            .iter()
            .find(|entry| entry.correlation_id() == image)
        else {
            return Ok(BlockPoll::EndOfImage);
        };
        let limit = i32::try_from(limit).map_err(io::Error::other)?;
        if image.try_block_poll(limit, consume) > 0 {
            Ok(BlockPoll::Consumed)
        } else if image.is_end_of_stream() || image.is_closed() {
            Ok(BlockPoll::EndOfImage)
        } else {
            Ok(BlockPoll::Idle)
        }
    }

    fn publication(&mut self, channel: &str, stream_id: i32) -> io::Result<i64> {
        if channel.split_once('?').is_some_and(|(_, query)| {
            query
                .split('|')
                .any(|part| part.starts_with("response-correlation-id="))
        }) {
            let id = self
                .client
                .add_exclusive_publication(driver_uri(channel)?, stream_id)
                .map_err(driver)?;
            self.replays.insert(id, None);
            return Ok(id);
        }
        let id = self
            .client
            .add_publication(driver_uri(channel)?, stream_id)
            .map_err(driver)?;
        self.publications.insert(id, None);
        Ok(id)
    }

    fn offer(&mut self, publication: i64, message: &[u8]) -> io::Result<OfferOutcome> {
        let mut scratch = [0; 8192];
        let bytes = scratch
            .get_mut(..message.len())
            .ok_or_else(|| io::Error::other("control message too long"))?;
        bytes.copy_from_slice(message);
        // The adapter owns the scratch bytes until the synchronous offer returns.
        let buffer = AtomicBuffer::wrap_slice(bytes);
        if self.replays.contains_key(&publication) {
            let Some(handle) = self.replay_handle(publication)? else {
                return Ok(OfferOutcome::NotConnected);
            };
            return outcome(lock(&handle)?.offer(buffer));
        }
        let Some(handle) = self.publication_handle(publication)? else {
            return Ok(OfferOutcome::NotConnected);
        };
        outcome(lock(&handle)?.offer(buffer))
    }

    fn remove_publication(&mut self, publication: i64) -> io::Result<()> {
        if self.replays.contains_key(&publication) {
            return self.remove_replay(publication);
        }
        if self.publications.contains_key(&publication) {
            let _handle = self.publication_handle(publication)?;
            if let Some(None) = self.publications.remove(&publication) {
                self.client
                    .cancel_publication(publication)
                    .map_err(driver)?;
            }
        }
        Ok(())
    }

    fn add_counter(&mut self, type_id: i32, key: &[u8], label: &str) -> io::Result<i64> {
        let id = self
            .client
            .add_counter(type_id, key, label)
            .map_err(driver)?;
        self.counters.insert(id, None);
        Ok(id)
    }

    fn set_counter(&mut self, counter: i64, position: i64) -> io::Result<bool> {
        let entry = self.counters.get_mut(&counter).ok_or_else(unknown)?;
        if entry.is_none() {
            match self.client.find_counter(counter) {
                Ok(handle) => *entry = Some(handle),
                Err(AeronError::Generic(GenericError::CounterNotReadyYet { .. })) => {
                    return Ok(false);
                }
                Err(error) => return Err(driver(error)),
            }
        }
        entry
            .as_ref()
            .expect("registered counter")
            .set_release(position);
        Ok(true)
    }

    fn remove_counter(&mut self, counter: i64) -> io::Result<()> {
        if let Some(entry) = self.counters.remove(&counter)
            && entry.is_none()
        {
            match self.client.find_counter(counter) {
                Ok(handle) => drop(handle),
                Err(AeronError::Generic(GenericError::CounterNotReadyYet { .. })) => {
                    self.client.cancel_counter(counter).map_err(driver)?;
                }
                Err(error) => return Err(driver(error)),
            }
        }
        Ok(())
    }
}

impl ReplayTransport for NativeTransport {
    fn open_replay(&mut self, spec: &ReplayPublicationSpec<'_>) -> io::Result<i64> {
        let channel = replay_channel(spec)?;
        let id = self
            .client
            .add_exclusive_publication(driver_uri(&channel)?, spec.stream_id)
            .map_err(driver)?;
        self.replays.insert(id, None);
        Ok(id)
    }

    fn replay_ready(&mut self, publication: i64) -> io::Result<Option<i32>> {
        self.replay_handle(publication)?
            .map(|handle| Ok(lock(&handle)?.session_id()))
            .transpose()
    }

    fn replay_connected(&mut self, publication: i64) -> io::Result<bool> {
        let Some(handle) = self.replay_handle(publication)? else {
            return Ok(false);
        };
        Ok(lock(&handle)?.is_connected())
    }

    fn offer_replay_block(&mut self, publication: i64, block: &[u8]) -> io::Result<OfferOutcome> {
        let Some(handle) = self.replay_handle(publication)? else {
            return Ok(OfferOutcome::NotConnected);
        };
        outcome(lock(&handle)?.offer_recorded_block(block))
    }

    fn offer_replay_padding(
        &mut self,
        publication: i64,
        length: usize,
    ) -> io::Result<OfferOutcome> {
        let Some(handle) = self.replay_handle(publication)? else {
            return Ok(OfferOutcome::NotConnected);
        };
        outcome(
            lock(&handle)?
                .append_recorded_padding(i32::try_from(length).map_err(io::Error::other)?),
        )
    }

    fn remove_replay(&mut self, publication: i64) -> io::Result<()> {
        if self.replays.contains_key(&publication) {
            let _handle = self.replay_handle(publication)?;
            if let Some(None) = self.replays.remove(&publication) {
                self.client
                    .cancel_exclusive_publication(publication)
                    .map_err(driver)?;
            }
        }
        Ok(())
    }

    fn replay_counter(&mut self, id: i32) -> io::Result<Option<ReplayCounter>> {
        let counters = self.client.counters_reader().map_err(driver)?;
        // The candidate's max_counter_id is a slot count. Check both endpoints
        // before reading the values buffer and bind the value to its registration.
        if id < 0 || id >= counters.max_counter_id() {
            return Ok(None);
        }
        let state = counters.counter_state(id).map_err(driver)?;
        if state == RECORD_UNUSED {
            return Ok(None);
        }
        // The pinned driver puts registration ID after the 8-byte counter value.
        let offset = CountersReader::counter_offset(id) + 8;
        let values = counters.values_buffer();
        let registration_id = values.get_volatile::<i64>(offset);
        let position = counters.counter_value(id).map_err(driver)? as i64;
        if counters.counter_state(id).map_err(driver)? != state
            || values.get_volatile::<i64>(offset) != registration_id
        {
            return Ok(None);
        }
        Ok(Some(ReplayCounter {
            registration_id,
            position,
            active: state == RECORD_ALLOCATED,
        }))
    }
}

fn replay_channel(spec: &ReplayPublicationSpec<'_>) -> io::Result<String> {
    use std::fmt::Write;
    let (media, query) = spec.channel.split_once('?').unwrap_or((spec.channel, ""));
    let mut channel = format!("{media}?");
    let mut linger = false;
    for parameter in query.split('|').filter(|parameter| !parameter.is_empty()) {
        let (key, _) = parameter.split_once('=').ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid replay channel parameter",
            )
        })?;
        if !matches!(
            key,
            "init-term-id" | "term-id" | "term-offset" | "term-length" | "mtu"
        ) {
            channel.push_str(parameter);
            channel.push('|');
            linger |= key == "linger";
        }
    }
    if !linger {
        channel.push_str("linger=5000000000|");
    }
    let term_length = i64::from(spec.term_length);
    let term_id = spec
        .initial_term_id
        .wrapping_add((spec.position / term_length) as i32);
    let offset = spec.position % term_length;
    write!(
        channel,
        "init-term-id={}|term-id={term_id}|term-offset={offset}|term-length={term_length}|mtu={}",
        spec.initial_term_id, spec.mtu_length
    )
    .map_err(io::Error::other)?;
    Ok(channel)
}

fn outcome<T>(result: Result<T, AeronError>) -> io::Result<OfferOutcome> {
    match result {
        Ok(_) => Ok(OfferOutcome::Published),
        Err(AeronError::NotConnected) => Ok(OfferOutcome::NotConnected),
        Err(AeronError::BackPressured) => Ok(OfferOutcome::BackPressured),
        Err(AeronError::AdminAction) => Ok(OfferOutcome::AdminAction),
        Err(AeronError::PublicationClosed) => Ok(OfferOutcome::Closed),
        Err(AeronError::MaxPositionExceeded) => Ok(OfferOutcome::MaxPositionExceeded),
        Err(error) => Err(driver(error)),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> io::Result<MutexGuard<'_, T>> {
    mutex
        .lock()
        .map_err(|_| io::Error::other("Aeron handle lock is poisoned"))
}

fn driver_uri(channel: &str) -> io::Result<CString> {
    // The pinned driver proxy has a 512-byte command buffer and the
    // subscription command has the largest fixed prefix at 32 bytes.
    if channel.len() > 480 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "channel exceeds native driver command capacity",
        ));
    }
    Ok(CString::new(channel)?)
}

fn driver(error: AeronError) -> io::Error {
    let kind = match error {
        AeronError::IllegalArgument(_)
        | AeronError::RegistrationException(_, _)
        | AeronError::ChannelEndpointException(_, _) => io::ErrorKind::InvalidInput,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, error.to_string())
}

fn unknown() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "unknown Aeron registration")
}

impl aerolith_archive::client::ClientTransport for NativeTransport {
    fn drive(&mut self) -> io::Result<()> {
        RecordingTransport::drive(self).map(|_| ())
    }

    fn next_correlation(&mut self) -> io::Result<i64> {
        self.client.next_correlation_id().map_err(driver)
    }

    fn subscribe(&mut self, channel: &str, stream: i32) -> io::Result<i64> {
        RecordingTransport::subscribe(self, channel, stream)
    }

    fn publish(&mut self, channel: &str, stream: i32) -> io::Result<i64> {
        RecordingTransport::publication(self, channel, stream)
    }

    fn offer(&mut self, publication: i64, message: &[u8]) -> io::Result<OfferOutcome> {
        RecordingTransport::offer(self, publication, message)
    }

    fn receive(&mut self, subscription: i64, output: &mut [u8]) -> io::Result<Option<usize>> {
        let Some(handle) = self.subscription(subscription)? else {
            return Ok(None);
        };
        let mut images = [0; 20];
        let count = {
            let handle = lock(&handle)?;
            self.fragments
                .retain(|&(id, image), _| id != subscription || handle.has_image(image));
            let count = images.len().min(handle.images().len());
            for (id, image) in images.iter_mut().zip(handle.images()) {
                *id = image.correlation_id();
            }
            count
        };
        for &image in &images[..count] {
            if let Some(size) = self.poll_control(subscription, image, output)? {
                return Ok(Some(size));
            }
        }
        Ok(None)
    }

    fn response_connected(&mut self, subscription: i64) -> io::Result<bool> {
        let Some(handle) = self.subscription(subscription)? else {
            return Ok(false);
        };
        Ok(lock(&handle)?.is_connected())
    }

    fn close_publication(&mut self, publication: i64) -> io::Result<()> {
        RecordingTransport::remove_publication(self, publication)
    }

    fn close_subscription(&mut self, subscription: i64) -> io::Result<()> {
        RecordingTransport::remove_subscription(self, subscription)
    }
}
