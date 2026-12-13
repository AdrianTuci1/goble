---
name: run-workflow
description: "How to write and run an Octomus dynamic workflow: a Rhai script that orchestrates agents with agent, parallel, phase, log, budget and complete. Use when work splits into independent or staged pieces, or when the user asks for a workflow. Do not use for a single delegated task."
metadata:
  icon: layers-three-01
  summary: "Run multi-agent Rhai workflows with phases, fan-out and budgets."
---

# Dynamic workflows

An Octomus workflow is a Rhai script run by the workflow runner. The script
decides which agents start, in what order, and what happens to their results.
Use it when the orchestration itself is code: a loop over files, a fan-out then
an aggregate, or a staged pipeline with a gate between stages.

For one delegated task use `spawn_subagent`. For a schedule, create the
workflow and then attach a cron trigger with `schedule_workflow`.

## Shape

Every script starts with a `meta` map. Its phases become the steps the UI
draws.

```rhai
let meta = #{
    name: "Review every changed file",
    description: "Fan out one reviewer per changed file, then merge the findings.",
    phases: [#{ title: "Review" }, #{ title: "Merge" }]
};
```

Then call the runner functions:

| Function | Purpose |
| --- | --- |
| `agent(prompt)` | Run one child agent and return its outcome |
| `agent(prompt, #{ label, phase, agent_type })` | Same, with a display label, phase and agent type |
| `parallel([...])` | Start independent calls together and return their results in order |
| `phase(title)` | Mark the current phase in the run rail |
| `log(line)` | Add a line to the run log |
| `budget()` | Read the run budget before a large fan-out |
| `complete(value)` | Finish the run with a result |
| `json_encode(value)` | Serialize a value for a prompt or result |

`agent` returns an object with `.text`, `.status` and `.agent_id` (or the
fields the installed runner exposes). Treat a failed child as data: inspect
`.status` and decide whether to retry, skip or stop.

## Fan out, then merge

```rhai
let meta = #{
    name: "Review changed files",
    description: "One reviewer per file, then a merged report.",
    phases: [#{ title: "Review" }, #{ title: "Merge" }]
};

phase("Review");
let files = ["src/a.rs", "src/b.rs", "src/c.rs"];
let calls = [];
for file in files {
    calls.push(|| agent("Review " + file + " for correctness regressions. Report findings only.", #{ label: file, phase: "Review" }));
}
let reviews = parallel(calls);

phase("Merge");
let merged = agent("Merge these reviews into one deduplicated list, most severe first:\n" + json_encode(reviews), #{ label: "merge", phase: "Merge" });
log("reviewed " + files.len() + " files");
complete(merged.text);
```

## Pipelines

There is no separate `pipeline` primitive. A staged pipeline is a loop with a
barrier where the next stage genuinely needs every prior result:

```rhai
phase("Extract");
let extracted = parallel(extract_calls);
phase("Verify");
let verified = parallel(verify_calls_from(extracted));
phase("Report");
complete(agent("Write the final report from " + json_encode(verified)).text);
```

Do not add a barrier just to keep phases tidy. If each item can flow through
all stages independently, keep it on one chain and let items finish at
different times.

## Budget and failure handling

- Check `budget()` before a fan-out larger than a handful of agents.
- Cap concurrency to what the task needs. More agents than pieces of work only
  adds cost.
- Give every child a self-contained prompt with the file paths it may read and
  the exact output contract.
- On a failed child, retry once with the failure in the prompt. If it fails
  again, report the failure and continue with the remaining results.
- Never let a child write outside the run workspace. Merge writes in the parent
  after reviewing the children's proposals.

## Creating and running

Call `create_workflow` with `name`, `steps`/`script` and optional `cron`. The
tool returns the workflow id. Run it, then poll `get_execution_status` until it
is terminal. `schedule_workflow` attaches a cron trigger; `update_workflow`
replaces the script and can reschedule.

Before delivering, read the run's log and agent outputs. A workflow that
"completed" with empty child results is a failure, not a success.
