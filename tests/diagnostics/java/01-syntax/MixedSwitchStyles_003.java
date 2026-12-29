//! varies: switch statement form
//! verdict: javac 27.0.1.1 reject h=2cbbd4cb4f815f17 compiler.err.switch.mixing.case.types@3:76
class Foo { void baz(int x) { switch(x) { case 1 -> System.out.println(x); default: break; } } }
                                                                        // ^^^^^^^^^^^^^^^ J01065 arrow-then-colon
