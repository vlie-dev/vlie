//! verdict: javac 25.0.5 reject h=7271051821e77f85 compiler.err.sealed.class.must.have.subclasses@2:8
sealed class S {}
//~^ J14017 sealed-class-without-subclass
