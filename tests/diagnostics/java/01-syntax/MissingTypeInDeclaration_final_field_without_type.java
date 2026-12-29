//! verdict: javac 27.0.1.1 reject h=fd92a6135e2d7d98 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:17 compiler.err.expected@2:18
class C { final y = 10; }
             // ^ J01054 final-field-without-type
//              ^ J06007
