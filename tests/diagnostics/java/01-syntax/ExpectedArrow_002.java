//! verdict: javac 25.0.5 reject h=7ee0d6c8c8b312a0 compiler.err.expected2@2:50
class Foo { void bar(int x) { switch (x) { case 2 return; } } }
                                              // ^ J01010 statement-after-case-value
