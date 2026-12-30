//! verdict: javac 27.0.1.1 reject h=a919e97f64b20d96 compiler.err.invalid.repeatable.annotation.repeated.and.container.present@8:5 compiler.err.invalid.repeatable.annotation.repeated.and.container.present@11:5
import java.lang.annotation.Repeatable;
@Repeatable(Tags.class)
@interface Tag {}
@interface Tags { Tag[] value(); }
class Holder {
    @Tag @Tag
    @Tags({})
    //~^ J15026 container-after-repeats
    void after() {}
    @Tags({})
    //~^ J15026 container-before-repeats
    @Tag @Tag
    void before() {}
}
