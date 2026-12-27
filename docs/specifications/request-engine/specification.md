# Request engine — specification

Send one HTTP request and report what happened, without ever blocking the interface.

## Must
- Any method, including custom ones; HTTP/1.1 and HTTP/2.
- Bodies: none, raw text (JSON, XML, text, JavaScript, HTML), form-urlencoded, multipart with text and file parts, a file as the whole body.
- States: Idle, Preparing, Running, Completed, Failed, Cancelled, TimedOut.
- Cancel at any point. A total timeout per request, with a global default.
- Follow redirects up to a limit, or not at all; report every hop.
- Decode gzip, brotli, deflate and zstd.
- Verify TLS by default. Turning it off is per request or a global setting, never silent.
- Optional proxy. Optional in-memory cookie jar.
- Keep at most N megabytes of a response in memory; the rest goes to a temporary file.
- Report time to headers, download time, total time, header and body sizes, protocol and remote address.
- Errors are classified (invalid URL, DNS, connection, TLS, timeout, cancelled, too many redirects, body read, file) with a message a person can act on.

## Must not
- Run on the UI thread.
- Put secret values in errors or logs.
