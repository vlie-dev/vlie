//! verdict: javac 27.0.1.1 reject h=c77b37a670a323db compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@4:23
// ===== file: m/module-info.java =====
module m {
    uses java.util.Map.Nope;
//~^ J06007 service-member-type-missing
}
