//! tests: J01102 two-dots
//! verdict: javac 25.0.5 reject h=4bb0fb539154ac8c compiler.err.illegal.dot@4:22
class Arguments {
    void take(Object.. args) {}
//                  ^^ J01102 two-dots
}
