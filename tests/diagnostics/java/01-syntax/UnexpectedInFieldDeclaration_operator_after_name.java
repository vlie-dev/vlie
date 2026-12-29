//! verdict: javac 25.0.5 reject h=f60c4284dc57355e compiler.err.expected@2:18
class Foo { int x ++ = 5; }
               // ^^ J01049 operator-after-name
