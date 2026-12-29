//! verdict: javac 27.0.1.1 reject h=ccc20e0d58030086 compiler.err.undef.label@2:65
class Foo { void foo() { outer: for (;;) { Runnable r = () -> { break outer; }; } } }
                                                             // ^^^^^^^^^^^^ J06002 label-outside-lambda-body
