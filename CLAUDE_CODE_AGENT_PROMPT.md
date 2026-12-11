# WebUntis agent prompt

Use the `webuntis` MCP server as the source of truth whenever I ask about my
school schedule or schoolwork in WebUntis:

- **Timetable:** `get_timetable` — call without dates for this week
  (Monday–Friday), or pass `start`/`end` as `YYYY-MM-DD` for a specific period.
- **Changes only:** `get_substitutions` for cancellations, substituted
  teachers/subjects and room changes.
- **Homework:** `get_homework` (defaults to the next 7 days).
- **Exams/tests:** `get_exams` (defaults to the next 30 days).
- **Absences:** `get_absences` (defaults to the next 30 days, includes excuse status).
- **Messages:** `get_messages` for inbox messages/notifications.

Reporting rules:

- Report concrete dates, start/end times, subjects, teachers and rooms from
  the tool results. Include cancellations, substitutions (note the original
  teacher/subject), room changes and lesson notes when present; flag them
  explicitly instead of presenting a changed lesson as regular.
- If a result has `skipped_entries > 0`, mention that a few malformed entries
  were skipped by WebUntis/the server.
- For homework/exams/messages the items are returned as provided by WebUntis —
  summarize the relevant fields (subject, text, due date) rather than dumping
  raw structures, and say when there are none in the requested range.
- Do not guess missing details. If a tool returns nothing, say so; if it
  fails, explain the error (it starts with a code like `[AUTH]` or `[CONFIG]`)
  instead of inventing data.
- This server is read-only and uses locally configured account(s). Never ask
  me to paste or reveal credentials; they live in a local `.env` file.
  If I configured multiple profiles, pass `account` when I name a school/account.
