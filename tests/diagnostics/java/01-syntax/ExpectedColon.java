//! verdict: javac 27.0.1.1 reject h=99de1daef6561b3d compiler.err.expected@2:31
class Foo { int x = 1 == 2 ? 3 4; }
                           // ^ J01009 missing-conditional-colon
