# Example: Command Hub

**Command Hub: Open Panel** shows a button for each kind of call and the newest results:
`sum` with good and bad arguments, the `guarded` command (refused until **Ready** is on), an
application command (`host.workspace.toggle_output`) and one that is not public.

`sum` and `guarded` are public commands with schemas and a `when`; the manifest declares them
and Loog checks arguments, results and the condition. Another extension needs the
`commands.call` capability to call them. **Run the Demo Calls** makes every call at once.
