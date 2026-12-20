#!/bin/bash
set -e

mkdir -p /var/log/supervisor
mkdir -p /home/subsync/.config
mkdir -p /home/subsync/Desktop
mkdir -p /tmp/runtime-subsync
chown -R subsync:subsync /home/subsync /tmp/runtime-subsync
chmod 700 /tmp/runtime-subsync
chown -R root:root /var/log/supervisor

export DISPLAY=:0
exec supervisord -c /etc/supervisor/conf.d/supervisord.conf
