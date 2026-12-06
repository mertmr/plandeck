# Calendar export

The tasks and milestones of a plan can be exported as an iCalendar (`.ics`) file, which Apple
Calendar, Outlook, Google Calendar and other RFC 5545 apps import.

![The File menu with Export to calendar (.ics)](01-file-menu.png)

![The browser build after exporting](02-exported.png)

The export includes every leaf task (summary rows are outline structure, not calendar entries):

- start and finish as floating local times, so a 9:00 task is at 9:00 in every calendar;
- milestones as all-day events on their finish date;
- a description with the WBS number, people, duration, % complete, phase, deadline and notes;
- the project and phase as categories, so a calendar can filter on either;
- stable UIDs per task, so importing a newer export updates the events instead of adding them again.

The desktop app offers it under **File → Export to calendar (.ics)…**, and the command line does
the same through `plandeck convert plan.mpp plan.ics`.
