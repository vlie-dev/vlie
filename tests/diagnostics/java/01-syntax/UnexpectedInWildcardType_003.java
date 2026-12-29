//! verdict: javac 27.0.1.1 reject h=065906a7ea0bd09b compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:11 compiler.err.expected2@2:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:22 compiler.err.expected@2:23
class C { List<? ++> x; }
              // ^^ J01062 operator-after-question-mark
//~^^ J06007
