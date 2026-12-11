const select = (selector) => document.querySelector(selector);
const catalog = select("#catalog");
const catalogStatus = select("#catalog-status");
const previewStatus = select("#preview-status");
const frames = select("#frames");
const previous = select("#previous");
const next = select("#next");
const refresh = select("#refresh");

let pages = ["0"];
let nextPage = null;
let previewRequest = 0;
let catalogRequest = 0;

async function api(path, options) {
  const response = await fetch(path, options);
  const data = await response.json();
  if (!response.ok) throw new Error(data.error);
  return data;
}

async function loadCatalog(requestedPages = pages) {
  const request = ++catalogRequest;
  previous.disabled = next.disabled = refresh.disabled = true;
  catalogStatus.textContent = "Loading recordings…";
  try {
    const data = await api("/api/list/" + requestedPages.at(-1));
    if (request !== catalogRequest) return;
    const rows = data.recordings.map((recording) => {
      const row = document.createElement("tr");
      const open = document.createElement("button");
      open.type = "button";
      open.className = "recording";
      open.textContent = recording.id;
      open.setAttribute("aria-label", "Preview recording " + recording.id);
      open.onclick = () => loadPreview(recording.id);
      row.insertCell().append(open);
      for (const field of ["stream", "channel", "source", "start", "stop"]) {
        row.insertCell().textContent = recording[field] ?? "Active";
      }
      return row;
    });
    catalog.tBodies[0].replaceChildren(...rows);
    catalog.hidden = rows.length === 0;
    catalogStatus.textContent = rows.length ? "" : "No recordings on this page.";
    pages = requestedPages;
    nextPage = data.next;
  } catch (error) {
    if (request === catalogRequest) catalogStatus.textContent = error.message;
  } finally {
    if (request === catalogRequest) {
      refresh.disabled = false;
      previous.disabled = pages.length === 1;
      next.disabled = nextPage === null;
    }
  }
}

async function loadPreview(id) {
  const request = ++previewRequest;
  const section = select("#preview");
  section.hidden = false;
  select("#preview-title").textContent = "Recording " + id + " · Frame preview";
  frames.replaceChildren();
  previewStatus.textContent = "Loading frames…";
  try {
    const data = await api("/api/preview/" + id);
    if (request !== previewRequest) return;
    previewStatus.textContent = data.more
      ? "Showing the first 50 frames."
      : data.frames.length + " frames";
    for (const frame of data.frames) {
      const item = document.createElement("article");
      const meta = document.createElement("div");
      meta.className = "muted";
      meta.textContent = frame.kind + " · Position " + frame.position + " · Flags 0x"
        + frame.flags + " · " + frame.bytes + " payload bytes";
      item.append(meta);
      if (frame.bytes) {
        const payload = document.createElement("pre");
        payload.textContent = (frame.text ?? "Hex  " + frame.hex) + (frame.truncated ? "…" : "");
        item.append(payload);
      }
      frames.append(item);
    }
  } catch (error) {
    if (request === previewRequest) previewStatus.textContent = error.message;
  }
}

refresh.onclick = () => loadCatalog();
previous.onclick = () => loadCatalog(pages.slice(0, -1));
next.onclick = () => loadCatalog([...pages, nextPage]);

select("#add").onsubmit = async (event) => {
  event.preventDefault();
  const status = select("#add-status");
  const input = select("#entries");
  const stream = select("#stream");
  const entries = input.value.split("\n").filter((line) => line.length > 0);
  const encoder = new TextEncoder();
  if (!entries.length || entries.length > 100 || entries.some((line) => encoder.encode(line).length > 992)) {
    status.textContent = "Enter 1–100 lines of up to 992 UTF-8 bytes each.";
    return;
  }

  const submit = event.submitter;
  submit.disabled = input.disabled = stream.disabled = true;
  status.textContent = "Saving…";
  try {
    const result = await api("/api/add/" + stream.valueAsNumber, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(entries),
    });
    input.value = "";
    status.textContent = "Saved " + result.count + " entries to recording " + result.id
      + " at stop position " + result.stop + ".";
    await Promise.all([loadCatalog(), loadPreview(result.id)]);
  } catch (error) {
    status.textContent = error.message;
  } finally {
    submit.disabled = input.disabled = stream.disabled = false;
  }
};

loadCatalog();
