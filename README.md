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
| `explain` | four `llama-bench` runs that split the time per token, see below | `-ngl 999 -fa on` |

Models come from `~/models/models.ini` (served by allam) and `~/lab/models/*.gguf`.
For `bench` and `batched` on a served model, the job unloads allam's model first and loads
it again afterwards, because the model only fits in memory once.
Before `bench` and `batched` start, the job checks `MemAvailable` against the model size plus
4 GiB and fails with a message in the log when it does not fit. Split GGUFs count all parts.

## Views

1. **run**: pick kind, model, args and label, start with enter. Live results, log, RAM, CPU, swap, allam state.
2. **results**: every run. Mark two runs with `a` and `b`, `d` deletes.
3. **compare**: B against A per test, with a noise check. A difference inside twice the
   combined standard deviation (2 % when unknown) counts as noise.
4. **history**: one test over all runs with the same model and kind.
5. **explain**: where the time per generated token goes, for every `explain` run.

## Explain

An `explain` run splits the time per generated token into parts:

- **bandwidth floor**: the weight bytes read per token divided by 310 GB/s, the measured
  Vulkan read bandwidth of the M1 Max. Read from the GGUF: experts count with
  `expert_used_count / expert_count`, embedding tables with one row, MTP layers not at all.
- **dispatch overhead**: dispatches per token times the cost of one dispatch. The count comes
  from `GGML_VK_PERF_LOGGER`. The cost comes from a second run with `GGML_VK_DISABLE_FUSION=1`:
  the extra time divided by the extra dispatches.
- **rest**: everything else. Shaders that read slower than the bandwidth, plus fixed cost per
  token (submits, sync, CPU).
- **context**: the extra time per token at 4096 tokens of context.

Below the bar, green + red are split by op type. `GGML_VK_PERF_LOGGER` gives every op with its
shape and count, but its timestamps carry a fixed offset per op (about 16 µs on Honeykrisp). The
smallest per-op time is taken as that offset and removed, and the rest is scaled so the ops add up
to the measured green + red. Read the times as shares. For matmuls the weight bytes come from the
shape and quant type, which gives each op its own GB/s against the 310 GB/s limit.

The job adds `-p`, `-n`, `-r` and `-d` itself, so leave them out of the args, and do not sweep
values. GPU timestamps on Honeykrisp are not reliable, so only wall-clock time is used. On tiny
models the noise is larger than the fusion effect, and the overhead stays unmeasured.

## Data

Everything lives in `~/lab/data` (override with `WORKBENCH_DATA`):

- `workbench.sqlite`: tables `runs` and `results`; `raw` keeps the full JSON of each result.
- `jobs/ID/`: `run.sh`, `log` (stderr), `out.jsonl` (stdout), `exit`.

Jobs run detached and survive closing the TUI. Results are read in when the TUI or the CLI
next sees the `exit` file.

`WORKBENCH_DUMP=DIR` writes every chart as PNG into `DIR`.
