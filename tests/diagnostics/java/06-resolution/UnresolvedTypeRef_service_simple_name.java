//! verdict: javac 27.0.1.1 reject h=e4750f72399c06cf compiler.err.cant.resolve(-,kindname.class)@4:10
// ===== file: m/module-info.java =====
module m {
    uses Nope;
//~^ J06007 service-simple-name-unresolved
}
