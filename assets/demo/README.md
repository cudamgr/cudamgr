# Demo recording

`switch.tape` records a real session with [vhs](https://github.com/charmbracelet/vhs):
two repositories, each pinned to a different toolkit, and `nvcc` reporting a
different version in each one.

```
vhs assets/demo/switch.tape     # writes switch.mp4
vhs -o switch.gif assets/demo/switch.tape
```

## What the recording needs

1. `cudamgr` on `PATH`, built from this checkout.
2. Both toolkits installed, since the whole point is a switch:

   ```
   cudamgr install 11.8 --minimal -y
   cudamgr install 12.6 --minimal -y
   ```

3. Two repositories under `~/src`, each with a `.cuda-version` file:

   ```
   mkdir -p ~/src/legacy-vision ~/src/llm-finetune
   echo 11.8.0 > ~/src/legacy-vision/.cuda-version
   echo 12.6.3 > ~/src/llm-finetune/.cuda-version
   ```

The tape runs `eval "$(cudamgr init)"` once and then relies on the shell hook, so
the switch happens on `cd` exactly as it does for a user. Nothing in the
recording is typed output; every line is produced by the binary.
