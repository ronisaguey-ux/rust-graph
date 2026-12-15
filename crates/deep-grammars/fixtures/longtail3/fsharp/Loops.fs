module Counter

let rec factorial n =
    if n <= 1 then 1 else n * factorial (n - 1)

let mutable counter = 0

let result = factorial 5
