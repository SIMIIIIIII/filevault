#!/bin/bash
set -x
echo "=== Environment Variables ==="
env | grep -E "DATABASE_URL|JWT_SECRET|BCRYPT_COST|PATH" || true
echo "=== Starting binary ===" 
sleep 2
"$@" || echo "Exit code: $?"




