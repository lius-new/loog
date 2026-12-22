# Example: Task List

Offers Git commands in the command palette (open it and type "Git"), grouped under the
extension's name. Choosing one starts it as a task in the first open folder and shows a panel
with the output as it arrives, with **Run again**, **Cancel** and **Close**. A finished task
raises a notification whose **Show output** action reopens the panel.

Needs the `tasks` and `notify` capabilities. Loog keeps no result model: showing results is
the extension's own UI.
