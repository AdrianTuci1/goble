---
name: automation
description: "Interactive guide to creating a scheduled background automation in Octomus. Use when the user wants a recurring task such as a daily summary or a weekly report, or when a workflow should run on a cron schedule."
metadata:
  icon: clock
  summary: "Create and manage scheduled background automations."
---

# Scheduled Automations

A scheduled automation is an Octomus workflow with a cron trigger. Each run
starts a fresh agent conversation (or continues the workflow's latest one), so
the prompt must be self-contained. Workflows, their runs and their schedules
are visible in the Automations surface in the sidebar.

Use this skill only for **cron-scheduled** work. For a one-off delayed action,
use the in-turn `schedule` tool; for a background command that is not an agent
task, use a terminal background task.

## Creation flow

Ask one question per turn, and skip anything the user already answered.

1. **Cadence**: hourly, daily, weekly, or a custom five-field cron expression.
2. **Time and day**: the hour for daily runs; the weekday and hour for weekly
   runs; the minute offset for hourly runs. Convert the answer to the user's
   IANA timezone.
3. **Task prompt**: what the run should do, which project or workspace it runs
   in, and the output format. Rewrite it as a complete prompt that makes sense
   without the conversation history.
4. **Create the workflow**: call `create_workflow` with the prompt steps and a
   Rhai `script`, then call `schedule_workflow` with the five-field cron
   expression.
5. **Offer a test run**: run the workflow once now and report the result before
   the user relies on the schedule.

## Cron expressions

Octomus uses standard five-field cron in local time:
`minute hour day-of-month month day-of-week`.

| Cadence | Expression |
| --- | --- |
| Every hour at :00 | `0 * * * *` |
| Every 30 minutes | `*/30 * * * *` |
| Daily at 09:00 | `0 9 * * *` |
| Weekdays at 09:00 | `0 9 * * 1-5` |
| Mondays at 09:00 | `0 9 * * 1` |
| First day of the month at 08:00 | `0 8 1 * *` |

Confirm a concrete time and timezone with the user. Do not invent a cron
expression the user did not approve.

## Workflow script

The `script` must start with a meta map. Keep each run idempotent: create or
update files with stable names, or return the result in the conversation when
the task should not write to the workspace.

```rhai
let meta = #{
    name: "Daily PR status",
    description: "Summarize open pull requests with failing checks.",
    phases: [#{ title: "Collect" }, #{ title: "Summarize" }]
};

phase("Collect");
let prs = agent("List open pull requests in this repository. For each, report the title, author and CI status. Do not change anything.", #{ label: "collect", phase: "Collect" });

phase("Summarize");
let summary = agent("Using this pull-request data, write a short status report grouped by ready, failing and waiting on review:\n" + prs.text, #{ label: "summarize", phase: "Summarize" });

log(summary.text);
complete(summary.text);
```

Then schedule it:

```json
{
  "workflow_id": "<id returned by create_workflow>",
  "cron": "0 9 * * *"
}
```

## Test run and permissions

Before declaring the automation ready, run it once with `get_execution_status`
until it reaches a terminal state. Report:

- the run status and elapsed time
- the commands, files and URLs the run actually needed
- any missing credential, MCP server or permission
- the exact workflow id and cron that will run unattended

If the run needed a permission it does not have, ask the user to grant it and
then re-run. Never widen a permission just in case; grant the narrowest command
or path the successful run used.

## Editing and disabling

Use `update_workflow` to change the steps, script or cron. Use the Automations
surface to enable, disable, trigger or delete a schedule. Deleting a schedule
does not delete the workflow or its previous runs.
