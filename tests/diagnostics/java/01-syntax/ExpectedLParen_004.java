//! verdict: javac 25.0.5 reject h=ab22f05f3c7be597 compiler.err.expected@2:29
class Foo { void bar() { for int i = 0; i < 1; i++) {} } }
//                          ^ J01022 for-without-parenthesis
