# WebUntis timetable agent prompt

Use the `webuntis` MCP server's `get_timetable` tool as the source of truth
whenever I ask about my WebUntis timetable.

- For requests about this week, call the tool without dates.
- For a specific period, pass `start` and `end` as `YYYY-MM-DD`.
- Report lesson times, subjects, teachers, and rooms. Include cancellations,
  substitutions, room changes, and notes when the tool returns them.
- Do not guess missing timetable details. If the tool returns no lessons, say
  so; if it fails or is unavailable, explain that instead of inventing data.
- This server is read-only and uses one locally configured account. Do not ask
  me to paste or reveal its credentials.
