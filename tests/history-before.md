# Rendering architecture

## Goals
- GPU-native rendering
- Predictable memory use
- Preserve document semantics

## Cache policy
- Rebuild all preview blocks on update
- Keep a full mirror of every block

The renderer uses a native GPU pipeline.

## Data flow
```text
Markdown → AST → Layout → GPU
```

## Document lifecycle
- Open on demand
- Preserve cursor and scroll position
- Keep cached resources after close

## Next steps
- [ ] Measure first-frame latency
- [ ] Verify 100 MB read-only documents
