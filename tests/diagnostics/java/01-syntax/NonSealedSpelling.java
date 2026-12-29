//! verdict: javac 27.0.1.1 reject h=671578b65bcf47a9 compiler.err.class.method.or.field.expected@4:1 compiler.err.non.sealed.sealed.or.final.expected@4:14
sealed interface Shape permits Square {}

non - sealed class Square implements Shape {}
//~^ J01093 non-sealed-with-spaces
