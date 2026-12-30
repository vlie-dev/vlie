//! release: 8
//! xlint: deprecation
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=da70d776de3cbe1d compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.has.been.deprecated@33:9 compiler.warn.has.been.deprecated@34:9 compiler.warn.has.been.deprecated@36:9
// javac knows the deprecation its parser reads from a doc comment before a
// class's first token whatever the file order, and the one `@Deprecated`
// gives only when the class's file comes first, as here. Vlie reports the
// first alone, because a build's file order isn't known (SPC-1830).
// ===== file: p/Annotated.java =====
package p;

@Deprecated
public class Annotated {
}
// ===== file: p/Documented.java =====
package p;

/** @deprecated use another */
@Deprecated
public class Documented {
}
// ===== file: p/TagAfterAnnotation.java =====
package p;

@SuppressWarnings("all")
/** @deprecated use another */
@Deprecated
public class TagAfterAnnotation {
}
// ===== file: q/User.java =====
package q;

import p.Annotated;
import p.Documented;
//~^ J30002 import-of-a-source-class-deprecated-by-its-doc-comment
import p.TagAfterAnnotation;

@SuppressWarnings("deprecation")
public class User {
    Annotated annotated;
    Documented documented;
    TagAfterAnnotation tagged;
}
