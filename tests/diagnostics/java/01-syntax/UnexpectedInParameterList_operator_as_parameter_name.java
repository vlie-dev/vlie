//! verdict: javac 27.0.1.1 reject h=775f84aab953046f compiler.err.expected@2:25
class Foo { void foo(int >>) { } }
                      // ^^ J01045 operator-as-parameter-name
