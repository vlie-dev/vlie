//! tests: J04007 auxiliary-annotation-used-from-another-file
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=5d3b1957bcf15f5d compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@14:6 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@16:13 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@18:7
// ===== file: p/Y.java =====
package p;
public class Y {}
@interface Marker {}
@interface Valued {
    String value();
}
// ===== file: p/U.java =====
package p;
class U {
    @Valued("x")
    //~^ J04007 auxiliary-annotation-used-from-another-file
    void m(@Marker int a) {}
    //~^ J04007 auxiliary-annotation-used-from-another-file
    @p.Marker
    //~^ J04007 auxiliary-annotation-used-from-another-file
    int f;
}
