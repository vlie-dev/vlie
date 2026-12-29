//! verdict: javac 27.0.1.1 reject h=b0bf614c3d351327 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:55 compiler.err.expected@2:58 compiler.err.expected@2:59
class Foo { java.util.function.Consumer<Integer> c = (123, 456) -> {}; }
//                                                    ^^^ J08001
//                                                       ^ J01002 numeric-parenthesized-operands-before-arrow
//                                                        ^ J01006 numeric-parenthesized-operands-before-arrow
