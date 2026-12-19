#!/bin/bash
set -e

mkdir -p /var/log/supervisor
mkdir -p /home/autosubsync/.config
mkdir -p /home/autosubsync/Desktop
mkdir -p /tmp/runtime-autosubsync
chown -R autosubsync:autosubsync /home/autosubsync /tmp/runtime-autosubsync
chmod 700 /tmp/runtime-autosubsync
chown -R root:root /var/log/supervisor

export DISPLAY=:0
exec supervisord -c /etc/supervisor/conf.d/supervisord.conf
