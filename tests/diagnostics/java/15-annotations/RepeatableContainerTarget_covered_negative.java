//! tests: J15023 covered-targets
//! expect: none
//! verdict: javac 27.0.1.1 accept h=019bec2b5496d898
import java.lang.annotation.ElementType;
import java.lang.annotation.Repeatable;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;
@Repeatable(Tags.class)
@Target(ElementType.TYPE_USE)
@interface Tag {}
@Target({ElementType.TYPE, ElementType.TYPE_PARAMETER, ElementType.ANNOTATION_TYPE})
@interface Tags { Tag[] value(); }
@Repeatable(Notes.class)
@Target({ElementType.TYPE, ElementType.METHOD})
@interface Note {}
@Target(ElementType.ANNOTATION_TYPE)
@interface Notes { Note[] value(); String origin() default ""; }
@Repeatable(Marks.class)
@Retention(RetentionPolicy.SOURCE)
@interface Mark {}
@Target({ElementType.MODULE, ElementType.PACKAGE, ElementType.RECORD_COMPONENT})
@interface Marks { Mark[] value(); }
