//! verdict: javac 25.0.5 reject h=b1f87822b0394e87 compiler.err.illegal.start.of.expr@2:65
class Foo { int f(int x) { return switch(x) { case 3 -> { yield ; } default -> 1; }; } }
                                                             // ^ J01064 yield-without-value
