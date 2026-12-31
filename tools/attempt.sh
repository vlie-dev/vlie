#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
#
# Runs a download with a time limit, tries it again when it fails or reaches
# the limit, and logs how long each attempt took. The workflows run every
# download through it, some before Rust is installed, so it is a script.
#
# usage: tools/attempt.sh NAME COMMAND [ARGUMENT...]
#
# ATTEMPT_LIMIT is the time limit of one attempt in seconds, and ATTEMPTS their
# number. The defaults end within nine minutes. Run `sudo tools/attempt.sh` for
# a command that needs root: a user can't stop a process of root.

set -uo pipefail

if [ "$#" -lt 2 ]; then
  echo "usage: tools/attempt.sh NAME COMMAND [ARGUMENT...]" >&2
  exit 2
fi
name=$1
shift
limit=${ATTEMPT_LIMIT:-170}
attempts=${ATTEMPTS:-3}

# With job control, each background job leads a process group of its own, so a
# signal reaches everything the command started.
set -m
status=1
for ((attempt = 1; attempt <= attempts; attempt++)); do
  echo "$name: attempt $attempt of $attempts, $limit seconds at most"
  start=$SECONDS
  "$@" &
  command=$!
  {
    sleep "$limit"
    kill -TERM -- "-$command"
    sleep 5
    kill -KILL -- "-$command"
  } > /dev/null 2>&1 &
  watchdog=$!
  status=0
  wait "$command" 2> /dev/null || status=$?
  kill -KILL -- "-$watchdog" 2> /dev/null
  wait "$watchdog" 2> /dev/null
  took=$((SECONDS - start))
  if [ "$status" -eq 0 ]; then
    echo "$name: done in $took seconds"
    exit 0
  fi
  if [ "$took" -ge "$limit" ]; then
    echo "$name: stopped after $took seconds"
  else
    echo "$name: failed with status $status after $took seconds"
  fi
  if [ "$attempt" -lt "$attempts" ]; then sleep "$((attempt * ${ATTEMPT_PAUSE:-5}))"; fi
done
echo "::error::$name: all $attempts attempts failed"
exit "$status"
