# Third-party notices

Melt is licensed under AGPL-3.0-only. Individual third-party components retain
their respective licenses.

## ModelThumbs

Preview selection rules and format-specific loaders are adapted from or informed
by [ModelThumbs](https://github.com/enzoballardin/model-thumbs), revision
`b1c03cc`, by 𝔢 𝔫 𝔷 𝔬; the rules for choosing a 3MF's stored image and for
rendering only the first plate of a slicer project follow revision `bf66616`.
The upstream MIT notice is preserved in
[LICENSES/model-thumbs-MIT.txt](LICENSES/model-thumbs-MIT.txt).

Melt implements its preview pipeline in Rust and does not bundle the upstream
application, Swift runtime or OpenCASCADE bridge.

Desktop packages include this document and the ModelThumbs MIT notice as bundle
resources alongside Melt's license. Rust dependencies retain their own license
declarations in Cargo metadata; `cargo deny check` audits the dependency graph.
