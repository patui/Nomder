# Partitioned Reading

Nomder renders this **sample document** without a browser. Here is a [regular link](https://example.com/) and a small command, `uname`.

## A shared reading layout

The Nomder and GitHub styles share a left-aligned preview and use the full available width. This paragraph illustrates how typography and the rhythm between sections can change without moving the left edge. 中文段落也应该沿同一阅读栏清楚地换行。

> Start with a passage you can actually read.
> Change the preview independently of the editor.

- [x] Preview and source can travel together.
- [ ] Keep the original Markdown semantics while reading.

### Something to run

```rust
fn main() {
    let greeting = "Hello, Markdown!";
    println!("{greeting}");
}
```

| Check | Expected |
| --- | --- |
| Preview style | Changes only the rendered view |
| Document source | Remains unchanged |

---

Closing text at the end of the example.
