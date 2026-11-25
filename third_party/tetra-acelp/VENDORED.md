# Vendored `tetra-acelp`

Vendored from https://github.com/misadeks/libtetra-acelp at commit
`44468c22905ea97aff706d60489842d8c07ceeab` (2026-11-25). The code is
MIT OR Apache-2.0; see `LICENSE-MIT` and `LICENSE-APACHE`.

`src/tables.rs` was generated with the upstream `populate` tool from ETSI's
free EN 300 395-2 reference archive (`en_30039502v010301p0.zip`). Those
codebook and window tables are ETSI reference data, not part of the
MIT/Apache code. They are kept here so the workspace builds offline; the
upstream project generates them locally for the same reason.

The upstream `tools/populate` workspace and `[workspace]` section are not
vendored. This directory is a plain path dependency and is not a member of
the DecLAB workspace.
