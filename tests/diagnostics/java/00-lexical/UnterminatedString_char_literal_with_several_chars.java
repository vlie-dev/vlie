//! verdict: javac 27.0.1.1 reject h=283b6f535eb3b0e7 compiler.err.unclosed.char.lit@2:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:22 compiler.err.unclosed.char.lit@2:23
class A { char c = 'ab'; }
//                 ^^^^ J00004 char-literal-with-several-chars
//                   ^ J06007
//                    ^ J00004
