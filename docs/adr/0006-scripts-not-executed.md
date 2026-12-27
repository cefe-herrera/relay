# 6. Scripts are stored but not executed

**Status:** accepted for this version

Pre-request and post-response scripts are parsed from `.http` files, shown in
an editor and written back unchanged. Relay does not run them: a script engine
with a safe API surface is its own piece of work (see the roadmap), and running
scripts from imported collections without a trust model would break the rule
that imports are only data.
