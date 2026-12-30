//! verdict: javac 27.0.1.1 reject h=b34407ac789b4c7f compiler.err.invalid.repeatable.annotation.retention@6:1 compiler.err.invalid.repeatable.annotation.retention@10:1
import java.lang.annotation.Repeatable;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
@Retention(RetentionPolicy.RUNTIME)
@Repeatable(Tags.class)
//~^ J15022 shorter-default-retention
@interface Tag {}
@interface Tags { Tag[] value(); }
@Repeatable(Notes.class)
//~^ J15022 shorter-explicit-retention
@interface Note {}
@Retention(RetentionPolicy.SOURCE)
@interface Notes { Note[] value(); }
