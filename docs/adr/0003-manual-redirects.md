# 3. Redirects are followed by Relay, not by reqwest

**Status:** accepted

**Decision.** The HTTP client is built with redirects disabled and the executor
follows them itself.

**Why.** An API client has to show each hop (status, location, timing), stop at
a configurable limit, cancel between hops, apply the cookie jar per hop, and
drop credentials when a redirect leaves the original origin (scheme and host).
reqwest's built-in policy exposes none of the intermediate responses.
