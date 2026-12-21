//! verdict: javac 25.0.5 reject h=ae25f91ee76d0bf8 compiler.err.expected@2:19
class Foo { String ++ = "x"; }
               // ^ J01019 operator-as-member-name
