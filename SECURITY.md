# Security

Report suspected vulnerabilities privately to the repository maintainer.
Use the repository's private vulnerability reporting form if available. If
the form is unavailable and you need a contact, open an issue asking for a
private reporting channel and omit vulnerability details.

Include the Aerolith commit, Aeron version, platform, affected component
and impact. Share sanitized logs, configuration or a minimal reproduction
through the private channel.

Use the MVP in a trusted environment. The standalone adapter defaults to
local IPC. Applications exposing an Archive across a trust boundary need
to supply appropriate authentication and authorization and qualify that
configuration for deployment.
