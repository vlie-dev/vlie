//! tests: J14018 closed-permitted-subtypes
//! tests: J14017 implicitly-permitted-nested-subtypes
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bd4a5a94740b1488
sealed interface Shape {}
final class Circle implements Shape {}
record Square(int side) implements Shape {}
non-sealed class Free implements Shape {}
sealed interface Node {
    record Leaf(int value) implements Node {}
    final class Pair implements Node {}
}
