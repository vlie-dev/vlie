//! varies: switch expression form
//! verdict: javac 27.0.1.1 reject h=61c33dfdfdcace25 compiler.err.not.exhaustive.details@3:37 compiler.err.switch.mixing.case.types@3:62
class Foo { int bar(int x) { return switch(x) { case 1 -> 1; case 2: yield 2; }; } }
                                                          // ^^^^^^^^^^^^^^^^ J01065 arrow-then-colon
//~^^ J22001
