//! verdict: javac 25.0.5 reject h=72218d62f0e1c7f7 compiler.err.varargs.invalid.trustme.anno(compiler.misc.varargs.trustme.on.non.varargs.accessor,-)@2:14
record Names(@SafeVarargs String... names) {}
//~^ J15039 record-component
