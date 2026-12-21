//! verdict: javac 25.0.5 reject h=9020ccd682472192 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:11 compiler.err.expected2@2:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:32
class C { List<Integer x = new ArrayList<>(); }
                    // ^ J01026 unclosed-type-arguments
//~^^ J06007
//~^^^ J06007
