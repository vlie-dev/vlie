//! verdict: javac 27.0.1.1 reject h=aa62907438b921ac compiler.err.invalid.repeatable.annotation.not.inherited@5:1
import java.lang.annotation.Inherited;
import java.lang.annotation.Repeatable;
@Inherited
@Repeatable(Tags.class)
//~^ J15025 container-not-inherited
@interface Tag {}
@interface Tags { Tag[] value(); }
