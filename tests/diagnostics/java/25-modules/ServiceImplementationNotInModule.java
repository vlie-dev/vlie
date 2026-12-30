//! verdict: javac 27.0.1.1 reject h=2bf7aea68abd579f compiler.err.service.implementation.not.in.right.module@7:5 compiler.err.service.implementation.must.be.subtype.of.service.interface@7:34
// ===== file: m/p/Codec.java =====
package p; public interface Codec {}
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.Codec with java.io.File;
    //~^ J25029 library-implementation
    //~^^ J25010 library-implementation
}
