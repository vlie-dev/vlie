//! verdict: javac 27.0.1.1 reject h=04112183f9bc6348 compiler.err.break.outside.switch.loop@2:26
class Foo { void foo() { break; } }
                      // ^^^^^^ J19001 no-enclosing-loop-or-switch
