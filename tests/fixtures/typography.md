# Typography

This fixture is the visual baseline for fastText. It mixes English, 中文，
**strong emphasis**, *emphasis*, ~~deleted text~~, [a relative link](./notes.md),
and `inline code` in one paragraph.

## Heading level two

Typography should remain calm at normal reading distance. Paragraphs need enough
space to breathe without turning a short document into a long page.

### Lists and tasks

- A short unordered item
- A longer unordered item that wraps onto another line and makes indentation,
  line height, and marker alignment easy to inspect
  - A nested item
- [x] A completed task
- [ ] An incomplete task

1. First ordered item
2. Second ordered item

> A block quote should be recognizable without competing with the document.
>
> 引用中的中文也需要保持清晰、舒适。

### Code

```swift
struct MarkdownDocument {
    let source: String
    let fileURL: URL?
}
```

### Table

| Element | Goal | Status |
| --- | --- | ---: |
| Body | Comfortable long-form reading | Ready |
| Code | Clear horizontal overflow | Review |
| Table | Quiet borders and useful spacing | Review |

---

![Relative image fixture](./assets/typography-example.svg)

###### Heading level six

The smallest heading must still be distinguishable from body copy.
