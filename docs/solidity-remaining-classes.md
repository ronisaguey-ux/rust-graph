# Solidity: the remaining loss classes

State of 2026-12-25 on `corpus45/solidity` (438 `.sol` files): **0 fallbacks**, 145 before,
and 0 loss rows, 194 before in 131 files. No file has an error node; 40 had 141. On 49 files
from elsewhere, nearly all snippets, 4 fall back and 9 did.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/solidity --no-cache --frce-report

## What remains

The 4 are texts that a compiler refuses: a contract that is never closed, `{ ... }` for a
body, and `is ..., {`. A few error nodes in a snippet are more than one in a hundred.

## What the 145 were

The shared line reader knew few words of Solidity and the walk of the CST had tables of its
own, so the two disagreed on what a type is. `(address who, uint48 from) = parse(a)` had two
types among its values in one and none in the other, `type(uint64).min` was a call,
`let f := shl(7, r)` was no assignment, and `data[4:36]` lost its name.

`solidity_scan.rs` now cuts a file into words, texts and operators, and `solidity_tokens.rs`
says what each is where it stands: a type, a name that is declared, a bracket and what it
encloses. A type is one token however long it is, and so are `pragma`, `import` and `using`.
In an `assembly` block the words are those of Yul. Both readers start from these tokens,
build one tree and record it with one writer, so they write the same facts.

Of 6,227 calls in the folder 4,544 find their target. There were 35,666 before, most of them types,
`returns`, the arithmetic of Yul and functions at their own declaration. The distinct edges
of the graph are 5,315 and were 3,117.

## What the facts say

A contract, library, interface, struct, enum, event, error and named type is a class.
`emit Paid(a)` and `revert Denied(a)` call it. A modifier is a function, and a function calls
the modifiers and base constructors in its head. The bases are kept last one first, the order
in which Solidity asks them. A named result is handed on at the end of the body.

`super.f()` leads to the next contract in the order in which Solidity asks the bases (C3), so
one that several share comes after all of them. `a.f()` leads to the library that
`using A for B` attaches, and a name to what an import hands on, through any number of files.

## What the facts leave out

- An index names nothing of its own: `a[n]` is `a`, and a field of `a[n]` is too.
- What a mapping or an array holds. `tokens[i].transfer()` finds no contract, and neither
  does a call on what a function gives back, unless a library is attached.
- Of functions with one name the first is meant, whatever the types of the values are.
- A function that is handed on as a value, `sort(a, less)`, is not called there.
- `super` asks the bases of the contract it stands in, not those of the one that inherits it.
- `abi`, `block`, `msg` and `tx` are no contracts. Their functions are calls without a target.
- `fallback` and `receive` are called by nobody, nor is what `call(data)` may reach.
- What a contract has from a base that is only imported without a name counts as called by a
  framework: `src/pipeline.rs` asks the names of the imports only. 111 edges are of this kind.
- Remappings such as `@openzeppelin/`, unless a folder of the tree has that name.
- More than 128 contracts that one inherits from.

## Where the next attempt should start

At the types of state variables. With the value type of a mapping and the result type of a
function in `facts.vars`, a call on either could find its contract as a variable does.
