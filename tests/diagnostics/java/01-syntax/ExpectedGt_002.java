//! verdict: javac 25.0.5 reject h=547b06801747c529 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:11 compiler.err.expected2@2:31
class C { Map<String, Integer x; }
                           // ^ J01026 unclosed-type-arguments
//~^^ J06007
