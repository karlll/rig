#!/bin/sh
# The three tasks of ../update-plan-tool.md, twice each. Needs valet and RIG_API_KEY.
# Usage: run.sh RIG OUTDIR   (absolute paths: the rig binary, a scratch directory)
# Token limits add up to 180 000 (each run may overshoot by its last call).
S=$(cd "$(dirname "$0")" && pwd)
RIG=${1:?usage: run.sh RIG OUTDIR}
O=${2:?usage: run.sh RIG OUTDIR}
: "${RIG_API_KEY:?set RIG_API_KEY to the valet token}"
mkdir -p "$O/out"
one() { # name, token limit, task
  for n in 1 2; do
    w="$O/work/$1-$n"; rm -rf "$w"; mkdir -p "$w"; cp -R "$S/fixture/." "$w/"
    log="$O/out/$1-$n"
    ( cd "$w" || exit
      "$RIG" --yes=write --stats --max-tokens "$2" "$3" \
        </dev/null >"$log.answer" 2>"$log.log"; echo "exit $?" >>"$log.log" )
    echo "$1 $n: $(grep -Ec '^rig: \[[0-9]+\] (plan|update_plan):' "$log.log") plan calls; $(tail -2 "$log.log" | tr '\n' ' ')"
  done
}
one simple 10000 "What does the function area return for a circle? Look in shapes.py."
one docs 40000 "For each Python file here, write docs/<name>.md with a short description of every function in it. Then write docs/index.md linking to all of them, and add a Documentation section to README.md that links to docs/index.md."
one change 40000 "Rename the function total to sum_prices everywhere it is defined or used, make it raise ValueError on a negative price, change the default currency to SEK, add a test for the negative price, and write CHANGES.md listing every change you made by file."
