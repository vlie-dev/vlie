//! verdict: javac 27.0.1.1 reject h=fcab5779b00b6999 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:11 compiler.err.expected2@2:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:23 compiler.err.expected@2:24
class C { List<? 123> x; }
              // ^^^ J01062 number-after-question-mark
//~^^ J06007
