//! tests: J30002 use-of-a-declaration-its-doc-comment-deprecates
//! xlint: deprecation
//! options: -Xlint:-dep-ann
//! verdict: javac 27.0.1.1 accept h=80e60cbfe7de8c05 compiler.warn.has.been.deprecated@82:6 compiler.warn.has.been.deprecated@85:41 compiler.warn.has.been.deprecated@87:9 compiler.warn.has.been.deprecated@90:23 compiler.warn.has.been.deprecated@90:38 compiler.warn.has.been.deprecated@90:53 compiler.warn.has.been.deprecated@94:15 compiler.warn.has.been.deprecated@96:15 compiler.warn.has.been.deprecated@98:15 compiler.warn.has.been.deprecated@100:15 compiler.warn.has.been.deprecated@102:28 compiler.warn.has.been.deprecated@105:10 compiler.warn.has.been.deprecated@107:18 compiler.warn.has.been.deprecated@112:16
// javac's parser marks a declaration deprecated when a doc comment before
// its first token carries `@deprecated`, with no `@Deprecated`: a class, a
// nested class, an interface, a constructor, a method, an annotation
// element, each declarator of a field and an enum constant.
// ===== file: p/Holder.java =====
package p;

public class Holder {
    /** @deprecated */
    public static int field;

    /** @deprecated */
    public static int first, second;

    /** @deprecated */
    public Holder() {}

    public Holder(int x) {}

    /** @deprecated */
    public static void method() {}

    /**
     * Text.
     * @deprecated use another
     */
    public static void laterLine() {}

    /** @deprecated */
    /** A second comment. */
    public static void firstOfTwo() {}

    /** @deprecated */
    public static class Nested {}
}
// ===== file: p/Old.java =====
package p;

/** @deprecated use another */
public class Old {}
// ===== file: p/Kinds.java =====
package p;

public class Kinds {
    public enum E {
        /** @deprecated */
        A,
        B
    }

    public record R(int x, int y) {
        /** @deprecated */
        public int x() {
            return x;
        }
    }

    public interface I {
        /** @deprecated */
        void m();
    }

    public @interface Ann {
        /** @deprecated */
        int value() default 0;
    }

    /** @deprecated */
    public interface Gone {}
}
// ===== file: q/Use.java =====
package q;

import p.Holder;
import p.Kinds;

class Use {
    p.Old old;
    //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates

    void run(Kinds.I i, Kinds.R r, Kinds.Gone gone) {
    //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        new Holder();
        //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        new Holder(1);
        int f = Holder.field + Holder.first + Holder.second;
        //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        //~^^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        //~^^^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        Holder.method();
        //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        Holder.laterLine();
        //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        Holder.firstOfTwo();
        //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        Holder.Nested n = null;
        //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        Kinds.E e = Kinds.E.A;
        //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        Kinds.E e2 = Kinds.E.B;
        i.m();
        //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        int x = r.x();
        //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
        int y = r.y();
    }

    @Kinds.Ann(value = 1)
    //~^ J30002 use-of-a-declaration-its-doc-comment-deprecates
    void annotated() {}
}
