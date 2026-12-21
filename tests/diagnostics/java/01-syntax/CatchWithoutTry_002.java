//! verdict: javac 25.0.5 reject h=eedbda96e34816bf compiler.err.catch.without.try@2:26
class Foo { void bar() { catch(RuntimeException e) { System.err.println(e); } } }
                      // ^^^^^ J01069 catch-as-statement
