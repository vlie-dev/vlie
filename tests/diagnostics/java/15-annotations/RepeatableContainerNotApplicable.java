//! verdict: javac 27.0.1.1 reject h=0fe646a1502aca5a compiler.err.invalid.repeatable.annotation.not.applicable@10:5
import java.lang.annotation.ElementType;
import java.lang.annotation.Repeatable;
import java.lang.annotation.Target;
@Repeatable(Tags.class)
@interface Tag {}
@Target(ElementType.FIELD)
@interface Tags { Tag[] value(); }
class Holder {
    @Tag
    //~^ J15027 container-not-applicable-on-declaration
    @Tag
    void method() {}
}
