//! verdict: javac 25.0.5 reject h=2d8be99aa9466ce3 compiler.err.break.outside.switch.loop@2:38
class Foo { void bar() { if (true) { break; } } }
                                  // ^^^^^^ J19001 no-enclosing-loop-or-switch
