# The word-box schemas, fetched rather than committed

`tests/word_box_schemas.rs` reads ALTO 4.4's and PAGE XML 2019-07-15's
published schemas into the first-party validator in
`tests/word_box_support/xsd.rs` (ROADMAP row FT-24,
[docs/design/word-boxes.md](../../../../docs/design/word-boxes.md)). Nothing
from the schemas is in this directory, and that is the point of it.

| What | Where from | Terms | In git |
| --- | --- | --- | --- |
| `alto-4-4.xsd`, 65 111 bytes | `https://www.loc.gov/standards/alto/v4/alto-4-4.xsd` | its comment names CC BY-SA 4.0, beside a waiver that names no licence | **no** — fetched, never committed |
| `xlink.xsd`, 3 180 bytes, which `alto-4-4.xsd` imports | `http://www.loc.gov/standards/xlink/xlink.xsd` | none stated | **no** |
| `pagecontent.xsd`, 85 826 bytes | `https://www.primaresearch.org/schema/PAGE/gts/pagecontent/2019-07-15/pagecontent.xsd` | none stated in the file its namespace serves | **no** |

- **Pinned by SHA-256**, recorded in `THIRDPARTY.md`'s *The word-box formats'
  published definitions* and in `tests/word_box_support/mod.rs`:
  `5564fd29d2dd090d8102b8a0aa081906afd677cd5ecc632312e56f21ea14702b` for
  ALTO, `f1f5bb6003165cdd8f6c1fcc32f8fd1f965e1681010f3b9806d9460bcffa8a3c` for
  XLink and `5d7da5af5f5e06d3b9cd1e78b407ffca1862f78ad9823ed89c302fb6409932d5`
  for PAGE XML. `fetch.sh` checks each after fetching it and deletes one that
  differs, and the test checks each again before reading it, so a schema
  republished in place fails loudly rather than validating against another
  file.
- **Why not committed.** `deny.toml` admits no copyleft, and CC BY-SA is
  share-alike; the other two state no licence at all, and material with no
  stated terms is not redistributable (ruling 18). The licences are the
  owner's to read before anything is committed.
- **Who judges.** The schemas are published data and the validator is this
  repository's code, so no outside program says whether a document is valid
  (ruling 13). The validator implements exactly the constructs the three
  schemas use and refuses every other one by name when a schema loads, so a
  schema that grows a construct fails to load rather than validating less.
- **Run it:** `sh crates/tinker-pdf/tests/word-box-schemas/fetch.sh`, then
  `TINKER_WORD_BOX_SCHEMAS=<absolute path it prints>
  TINKER_WORD_BOX_SCHEMAS_REQUIRED=1 cargo test -p tinker-pdf --test
  word_box_schemas -- --nocapture`. The test prints `word-box-schemas: RAN`
  when it read the schemas and `word-box-schemas: SKIPPED` when it could not;
  `TINKER_WORD_BOX_SCHEMAS_REQUIRED=1` makes a skip a failure, and a local run
  that proves the harness or a writer sets it.
