//! verdict: javac 27.0.1.1 reject h=5d0d203feb377543 compiler.err.invalid.repeatable.annotation.value.return@3:1 compiler.err.invalid.repeatable.annotation.value.return@7:1 compiler.err.invalid.repeatable.annotation.value.return@11:1 compiler.err.invalid.repeatable.annotation.value.return@13:1
import java.lang.annotation.Repeatable;
@Repeatable(Tags.class)
//~^ J15020 value-not-an-array-of-the-repeatable-type
@interface Tag {}
@interface Tags { String value(); }
@Repeatable(Notes.class)
//~^ J15020 value-not-an-array-of-the-repeatable-type
@interface Note {}
@interface Notes { Note value(); }
@Tag
//~^ J15020 value-not-an-array-of-the-repeatable-type
@Tag
//~^ J15020 value-not-an-array-of-the-repeatable-type
class Holder {}
