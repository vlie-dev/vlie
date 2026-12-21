//! verdict: javac 25.0.5 reject h=aa84b32bf160ff69 compiler.err.break.outside.switch.loop@2:32
class Foo { void baz() { try { break; } catch(Exception e) {} } }
                            // ^^^^^^ J19001 no-enclosing-loop-or-switch
