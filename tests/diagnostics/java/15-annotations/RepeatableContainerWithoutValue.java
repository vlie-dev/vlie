//! verdict: javac 27.0.1.1 reject h=e58a1b424c5d3875 compiler.err.invalid.repeatable.annotation.no.value@3:1 compiler.err.invalid.repeatable.annotation.no.value@7:1 compiler.err.invalid.repeatable.annotation.no.value@9:1
import java.lang.annotation.Repeatable;
@Repeatable(Tags.class)
//~^ J15019 container-without-value
@interface Tag {}
@interface Tags {}
@Tag
//~^ J15019 container-without-value
@Tag
//~^ J15019 container-without-value
class Holder {}
