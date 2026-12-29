//! verdict: javac 27.0.1.1 reject h=ae25f91ee76d0bf8 compiler.err.expected@2:19
class Foo { String ++ = "x"; }
               // ^ J01019 operator-as-member-name
