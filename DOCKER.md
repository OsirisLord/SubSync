# Docker

The repository includes two Debian Bookworm images:

- `Dockerfile` builds the desktop GUI and runs it under Xvfb, Fluxbox, and
  noVNC on port `6080`.
- `Dockerfile.cli` builds the headless CLI with `ffmpeg` and `ffprobe`.

Build and run them with:

```powershell
docker build --file Dockerfile --tag subsync-desktop:local .
docker build --file Dockerfile.cli --tag subsync-cli:local .
docker compose up --build -d
```

Open `http://localhost:6080` for the desktop UI. The CLI image can be checked
with `docker compose run --rm subsync-cli --help` or
`docker compose run --rm subsync-cli engines --json`.

GitHub Actions builds both images, runs the CLI smoke commands, and starts the
desktop container until the noVNC endpoint responds. Docker is optional for the
Windows release workflow.
