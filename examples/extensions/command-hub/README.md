# Example: Command Hub

`sum` and `guarded` are public commands with schemas and a `when`; the manifest declares them
and Loog checks arguments, results and the condition. **Command Hub: Run the Demo Calls** calls
`sum` with good and bad arguments, `guarded` while it is not ready, an application command
(`host.workspace.toggle_output`) and one that is not public; each ends with a result or a
reason in the Output panel. **Toggle Ready** flips the context key that `guarded` reads.
Another extension needs the `commands.call` capability to call these.
