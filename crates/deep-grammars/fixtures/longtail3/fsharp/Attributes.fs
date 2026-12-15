module Attributes

[<Struct>]
type Point = { X: int; Y: int }

[<NoEquality; NoComparison>]
type Shape =
    | Circle of float
    | Square of float

[<Literal>]
let answer = 42
