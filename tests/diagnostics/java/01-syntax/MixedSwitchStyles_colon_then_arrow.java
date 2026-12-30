//! verdict: javac 27.0.1.1 reject h=c7cbd7a02d637934 compiler.err.switch.mixing.case.types@2:58
class Foo { void foo(int x) { switch(x) { case 1: break; case 2 -> {} } } }
                                                      // ^^^^^^^^^^^^ J01065 colon-then-arrow
