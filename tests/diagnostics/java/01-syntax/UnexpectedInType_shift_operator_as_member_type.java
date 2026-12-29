//! verdict: javac 27.0.1.1 reject h=f96fce9a27349aee compiler.err.illegal.start.of.type@2:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:16 compiler.err.expected@2:17
class Foo { >> x; }
         // ^^ J01030 shift-operator-as-member-type
             // ^ J01019
//~^^^ J06007
