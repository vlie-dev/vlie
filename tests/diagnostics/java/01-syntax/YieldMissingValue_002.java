//! verdict: javac 25.0.5 reject h=8933199ba6438627 compiler.err.illegal.start.of.expr@2:64
class Foo { int f(int x) { return switch(x) { case 2 -> { yield; } default -> 0; }; } }
                                                            // ^ J01064 yield-without-value
