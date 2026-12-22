# Rendering architecture

## Goals
- GPU-native rendering
- Predictable memory use
- Preserve document semantics

## Cache policy
- Reuse immutable layout blocks
- Retire unused document caches
- Preserve source mapping

The renderer uses a native GPU pipeline.

## Data flow
```text
Markdown → AST → Layout → GPU
```

## Document lifecycle
- Open on demand
- Preserve cursor and scroll position
- Release resources after close

## Next steps
- [ ] Measure first-frame latency
- [ ] Verify 100 MB read-only documents
