#!/bin/sh
# A stand-in server for version inspection.
if [ "$1" = version ]; then
  if [ "$2" = --json ]; then
    echo '{"name":"vlie","version":"0.0.1","editor_protocol":2,"editor_features":{"protocol":2,"initializationOptions":["telemetry"],"commands":["vlie.sync","vlie.restart","vlie.showReferences"]},"daemon_state":"none"}'
  else
    echo 'vlie 0.0.1'
  fi
fi
