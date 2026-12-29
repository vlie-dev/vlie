//! tests: J15006 repeatable-declared
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f513f3cbe9d8cabe
import java.lang.annotation.*;
@Repeatable(Tags.class) @interface Tag {}
@interface Tags { Tag[] value(); }
@interface Once {}
@Tag @Tag class C { @Once int f; }
