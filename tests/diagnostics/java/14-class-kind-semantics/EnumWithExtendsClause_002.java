//! verdict: javac 27.0.1.1 reject h=19ec5f9620cf126b compiler.err.expected@2:12 compiler.err.enum.constant.expected@2:13 compiler.err.cant.resolve(-,kindname.class)@2:30 compiler.err.expected@2:37 compiler.err.expected@2:51 compiler.err.premature.eof@2:53
enum Planet extends Object { MERCURY, VENUS, EARTH }
         // ^^^^^^^^^^^^^^ J14001 extends-class
//         ^ J01021
//                           ^ J06007
//                                  ^ J01019
//                                                ^ J01001
//                                                  ^ J01004
