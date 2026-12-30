//! tests: J01107 unresolved-name
//! verdict: javac 27.0.1.1 reject h=70458484077c14ba compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@4:21
class Parens {
    Object value = (missing); //~ J06004
}
