//! verdict: javac 27.0.1.1 reject h=e8566267ff7fdddf compiler.err.invalid.repeatable.annotation.not.documented@5:1
import java.lang.annotation.Documented;
import java.lang.annotation.Repeatable;
@Documented
@Repeatable(Tags.class)
//~^ J15024 container-not-documented
@interface Tag {}
@interface Tags { Tag[] value(); }
