# workbench

Benchmark TUI for local LLMs. Runs llama.cpp benchmarks and server tests as background
jobs, stores every result in SQLite, and compares runs with charts drawn through the kitty
graphics protocol.

```sh
nix run .                          # TUI
nix run . -- run bench MODEL [ARGS]  # run from the shell and wait
nix run . -- models                # list models
```

## Kinds

| kind | runs | default args |
| --- | --- | --- |
| `bench` | `llama-bench -m MODEL ARGS -o jsonl` | `-ngl 999 -fa on -p 512 -n 128` |
| `batched` | `llama-batched-bench -m MODEL ARGS --output-format jsonl` | `-ngl 999 -fa on -c 4096 -npp 128 -ntg 64 -npl 1,2,4` |
| `server` | chat requests to allam's router on `127.0.0.1:8080` | `-n 256 -r 3 -p 'prompt'` |

Models come from `~/models/models.ini` (served by allam) and `~/lab/models/*.gguf`.
For `bench` and `batched` on a served model, the job unloads allam's model first and loads
it again afterwards, because the model only fits in memory once.
Before `bench` and `batched` start, the job checks `MemAvailable` against the model size plus
4 GiB and fails with a message in the log when it does not fit.

## Views

1. **run**: pick kind, model, args and label, start with enter. Live results, log, RAM, CPU, swap, allam state.
2. **results**: every run. Mark two runs with `a` and `b`, `d` deletes.
3. **compare**: B against A per test, with a noise check. A difference inside twice the
   combined standard deviation (2 % when unknown) counts as noise.
4. **history**: one test over all runs with the same model and kind.

## Data

Everything lives in `~/lab/data` (override with `WORKBENCH_DATA`):

- `workbench.sqlite`: tables `runs` and `results`; `raw` keeps the full JSON of each result.
- `jobs/ID/`: `run.sh`, `log` (stderr), `out.jsonl` (stdout), `exit`.

Jobs run detached and survive closing the TUI. Results are read in when the TUI or the CLI
next sees the `exit` file.

`WORKBENCH_DUMP=DIR` writes every chart as PNG into `DIR`.
