# Examples

Small Gloss programs that compile to x86-64 Linux executables with today's compiler.

| Program | What it shows |
|---|---|
| [fizzbuzz.gloss](fizzbuzz.gloss) | A counting loop, `remainder of`, and an `if` chain; has tests |
| [gcd.gloss](gcd.gloss) | Euclid's greatest common divisor by recursion, and the least common multiple built on it; has tests |
| [primes.gloss](primes.gloss) | Trial division in a feature that gives yes or no, used as a condition; has tests |
| [fibonacci.gloss](fibonacci.gloss) | Fibonacci numbers two ways: a loop, and recursion that checks it; has tests |
| [collatz.gloss](collatz.gloss) | Collatz step counts in a `repeat while`, and the longest run below 31; has tests |
| [square_root.gloss](square_root.gloss) | Newton's method on fixed-point numbers, and `as text with 2 places`; has tests |
| [palindromes.gloss](palindromes.gloss) | Reversing a number's digits with `remainder of` and `whole of`; has tests |
| [binary_search.gloss](binary_search.gloss) | Binary search: finding a hidden number in a range, counting the steps, and the whole square root of a number; has tests |
| [bubble_sort.gloss](bubble_sort.gloss) | Bubble sort on a copy of a list: swapping with `set item i of`, stopping early once a pass makes no swap, and counting the passes; has tests |
| [linked_list.gloss](linked_list.gloss) | A linked list of `Cell` records, each holding the next `or nothing`: built by recursion, walked with `repeat while c is not nothing`, reversed, with a cell removed or added at the end; changing a copy leaves the original as it was; has tests |
| [tree.gloss](tree.gloss) | A binary search tree of `Node` records with `left` and `right as Node or nothing`: insert by recursion, search with `repeat while`, size, height, and an in-order walk that gives the values sorted; inserting into a copy leaves the original as it was; has tests |
| [expenses.gloss](expenses.gloss) | A table: `clear`, `append`, `save` to `expenses.csv`, then `load` it back and show it; approved by `expenses.allow`; has tests |
| [report.gloss](report.gloss) | A read-only table loaded from the committed `report.csv`, with totals and a `paid` truth column; has tests |
| [inventory.gloss](inventory.gloss) | A table that is loaded, changed through its loop variable (a sale lowers `stock`), appended to and saved back to `inventory.csv`; approved by `inventory.allow`; running it rewrites `inventory.csv`, so run it from a copy; has tests |
| [expenses_split/main.gloss](expenses_split/main.gloss) | A program in five files (`data.gloss`, `reports.gloss`, `billing/reports.gloss`, `models.gloss`): every reference to another file is written with `of` and the file, for features, records and a table of another file's record; has tests in several files; building it writes the executable `main` beside `main.gloss` in that folder (ignored by git). Its table is `expenses.csv`, found in the folder you run `main` from, as every file is; `main.files/` holds the starting copy that the test puts there, so run it with `cd examples/expenses_split && cp main.files/expenses.csv . && ./main` (the copy is ignored by git too) |

Programs that use files are approved by the `<name>.allow` beside them, and find their files in the folder they are run from; `tests/examples.rs` runs every example in a temporary copy of this folder, so `expenses.gloss` never leaves an `expenses.csv` or changes `inventory.csv` here.

Tests: every example has `test` blocks, which are not part of the built program. `gloss test examples/gcd.gloss` runs them on Linux and prints each title with `pass` or `fail`; each `<name>.tests.out` is exactly that output, and `tests/examples.rs` checks it.

Build and run one (on a Mac, through the `gloss-amd64` OrbStack machine):

```
gloss build examples/primes.gloss
orb -m gloss-amd64 ./examples/primes
```

On x86-64 Linux, run `./examples/primes` directly. Each `<name>.out` is the output the program
must show; `tests/examples.rs` builds and runs every example and checks it, and checks that each
one is already in the layout `gloss format` writes.
