//! release: 15
//! verdict: javac 27.0.1.1 reject h=2df6f82d572a94c9 compiler.err.local.enum@5:9
class Locals {
    void local() {
        enum Color { RED }
//      ^^^^^^^^^^ J27014 local-enum-below-release-16
    }
}
