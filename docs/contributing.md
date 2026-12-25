# Contributing

Thank you for improving Gulfstream. Start with [CONTRIBUTING.md](https://github.com/gulfstream-rs/gulfstream/blob/main/CONTRIBUTING.md) in the repository.

```bash
make verify
```

runs everything the pull request will be checked for: formatting, lints, tests, the web interface, packaging and this documentation.

To test a running server from outside, use the smoke test. It registers an account, uploads a video, plays it, reads the statistics and cleans up:

```bash
node scripts/smoke-test.mjs http://localhost:8080 video.mp4
```

When you change the API or a setting, change these together: the code with its validation, `openapi.yaml`, `config/gulfstream.example.toml` and the matching page here.
