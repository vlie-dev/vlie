//! verdict: javac 27.0.1.1 reject h=98462ed0803c8cef compiler.err.expected2@2:50
class Foo { void bar(int x) { switch (x) { case 1 break; } } }
                                              // ^ J01010 statement-after-case-value
