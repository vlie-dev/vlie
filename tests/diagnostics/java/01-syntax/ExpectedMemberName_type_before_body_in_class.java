//! tests: J01019 type-before-body
//! verdict: javac 25.0.5 reject h=66335ca0aa5328f4 compiler.err.expected@4:14
class Handler {
    Exception {}
//           ^ J01019 type-before-body
    int count;
}
