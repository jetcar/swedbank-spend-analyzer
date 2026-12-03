#!/bin/bash
set -euo pipefail
if [[ ${SSH_ORIGINAL_COMMAND:-} =~ ^check-deployer\ ([0-9a-f]{64})$ ]]; then
    expected=${BASH_REMATCH[1]}
    actual=$(sha256sum /usr/local/sbin/finance-deploy)
    [[ ${actual%% *} == "$expected" ]] || { echo 'Installed deployer is outdated; an administrator must install the reviewed script.' >&2; exit 1; }
    exit 0
fi
if [[ ${SSH_ORIGINAL_COMMAND:-} =~ ^deploy\ ([0-9a-f]{40})$ ]]; then
    exec sudo -n /usr/local/sbin/finance-deploy "${BASH_REMATCH[1]}"
fi
echo 'Only deploy <commit SHA> or check-deployer <SHA256> is permitted.' >&2
exit 2
