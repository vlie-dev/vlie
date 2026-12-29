//! verdict: javac 27.0.1.1 reject h=0e4a449e4b816f23 compiler.err.invalid.repeatable.annotation.elem.nondefault@3:1 compiler.err.duplicate.annotation.invalid.repeated@7:1
import java.lang.annotation.Repeatable;
@Repeatable(Tags.class)
//~^ J15021 element-without-default
@interface Tag {}
@interface Tags { Tag[] value(); String origin(); }
@Tag
//~^ J15006 container-element-without-default
@Tag
class Holder {}
