//! verdict: javac 27.0.1.1 reject h=df34ca7b1cdbee45 compiler.err.expected@2:12 compiler.err.enum.constant.expected@2:13 compiler.err.cant.resolve(-,kindname.class)@2:36 compiler.err.expected@2:38 compiler.err.expected@2:44 compiler.err.premature.eof@2:46
enum Status extends Serializable { OK, FAIL }
         // ^^^^^^^^^^^^^^^^^^^^ J14001 extends-interface
//         ^ J01021
//                                 ^ J06007
//                                   ^ J01019
//                                         ^ J01001
//                                           ^ J01004
