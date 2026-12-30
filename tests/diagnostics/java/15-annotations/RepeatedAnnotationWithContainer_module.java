//! tests: J15026 container-after-repeats
//! module-source-path: none
//! verdict: javac 27.0.1.1 reject h=9eef1174daceb914 compiler.err.invalid.repeatable.annotation.repeated.and.container.present@16:1
// ===== file: p/R.java =====
package p;
import java.lang.annotation.Repeatable;
@Repeatable(Rs.class)
public @interface R {}
// ===== file: p/Rs.java =====
package p;
public @interface Rs { R[] value(); }
// ===== file: module-info.java =====
import p.R;
import p.Rs;
@R @R
@Rs({})
//~^ J15026 container-after-repeats
module m {
    exports p;
}
