# LLM-BROKER

`llm-broker` is a broker service allowing usage of a pool of services running on multiple machines.

Configure `ironghost.yaml`.

Run in dev mode:

```bash
cargo run ../../ironghost.yaml
```

Run from binary:

```bash
cargo build
./target/debug/llm-broker ../../ironghost.yaml
```