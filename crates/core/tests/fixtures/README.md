# Golden fixtures

The `expected` files record what aitrack 4.x produced, compared by value rather than by byte. The
scripts that wrote them imported the 4.x TypeScript library and were removed with it; git history
keeps them at the same paths.

4.x also read Cursor. Its cases are gone, and the `usage` and `display` outputs that carried a
Cursor section were written again without it by the 5.0 code that matched the recordings.

`pricing/costs-bundled.json` follows the tables: when a rate in `crates/pricing/tables` changes, the
rows of that model and `updatedAt` are written again by the current code.

7.0 changed two outputs on purpose, and the affected values were written again: a day costs the sum of
its models and its projects follow (`usage`, `store`), and machine files are schema version 3 (`store`).
Cases that only existed for JavaScript, such as a model named `toString`, are gone.
