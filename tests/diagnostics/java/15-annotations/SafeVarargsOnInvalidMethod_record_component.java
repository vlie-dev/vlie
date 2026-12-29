//! verdict: javac 27.0.1.1 reject h=b95ccb57e5171097 compiler.err.varargs.invalid.trustme.anno(compiler.misc.varargs.trustme.on.non.varargs.accessor,-)@2:14
record Names(@SafeVarargs String... names) {}
//~^ J15044 record-component
