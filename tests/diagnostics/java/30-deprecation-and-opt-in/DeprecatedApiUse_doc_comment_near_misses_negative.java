//! tests: J30002 use-of-a-declaration-its-doc-comment-deprecates
//! expect: none
//! xlint: deprecation
//! options: -Xlint:-dep-ann
//! verdict: javac 27.0.1.1 accept h=a50e363af3178b43
// javac's parser reads `@deprecated` only from a doc comment before a
// declaration's first token, and only as a block tag: a doc comment after
// an annotation, a block or line comment, an inline `{@deprecated}`, a
// longer word or a mention mid-line deprecates nothing.
// ===== file: p/Holder.java =====
package p;

public class Holder {
    @SuppressWarnings("x")
    /** @deprecated */
    public static void afterAnnotation() {}

    /* @deprecated */
    public static void blockComment() {}

    // @deprecated
    public static void lineComment() {}

    /** {@deprecated} */
    public static void inlineTag() {}

    /** @deprecatedX */
    public static void longerWord() {}

    /** Mentions @deprecated mid-line. */
    public static void midLine() {}
}
// ===== file: q/Use.java =====
package q;

import p.Holder;

class Use {
    void run() {
        Holder.afterAnnotation();
        Holder.blockComment();
        Holder.lineComment();
        Holder.inlineTag();
        Holder.longerWord();
        Holder.midLine();
    }
}
