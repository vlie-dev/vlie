//! tests: J15024 container-documented-and-inherited
//! tests: J15026 container-beside-one-annotation
//! tests: J15027 container-applicable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3cbcebceafcdc539
import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Inherited;
import java.lang.annotation.Repeatable;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;
import java.util.List;
@Documented
@Inherited
@Retention(RetentionPolicy.RUNTIME)
@Repeatable(Tags.class)
@interface Tag { String value(); }
@Documented
@Inherited
@Retention(RetentionPolicy.RUNTIME)
@interface Tags { Tag[] value(); }
@Repeatable(Uses.class)
@Target(ElementType.TYPE_USE)
@interface Use {}
@Target(ElementType.TYPE_USE)
@interface Uses { Use[] value(); }
@Tag("a")
@Tag("b")
class Holder {
    @Tag("c") @Tags({}) void beside() {}
    @Tag("d") @Tag("e") int field;
    List<@Use @Use String> names;
}
