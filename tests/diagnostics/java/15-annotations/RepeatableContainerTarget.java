//! verdict: javac 27.0.1.1 reject h=cbf406d015ea7335 compiler.err.invalid.repeatable.annotation.incompatible.target@5:1 compiler.err.invalid.repeatable.annotation.incompatible.target@11:1 compiler.err.invalid.repeatable.annotation.incompatible.target@16:1
import java.lang.annotation.ElementType;
import java.lang.annotation.Repeatable;
import java.lang.annotation.Target;
@Repeatable(Tags.class)
//~^ J15023 container-adds-a-target
@Target(ElementType.METHOD)
@interface Tag {}
@Target({ElementType.METHOD, ElementType.FIELD})
@interface Tags { Tag[] value(); }
@Repeatable(Notes.class)
//~^ J15023 container-without-target
@Target(ElementType.METHOD)
@interface Note {}
@interface Notes { Note[] value(); }
@Repeatable(Marks.class)
//~^ J15023 container-targets-a-type-parameter
@interface Mark {}
@Target(ElementType.TYPE_PARAMETER)
@interface Marks { Mark[] value(); }
