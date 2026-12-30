//! tests: J05016 class-file-superclass
//! verdict: javac 27.0.1.1 reject h=55fff92695e152d3 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@25:5
// ===== file: classpath/lib/p/Outer.java =====
package p;

public class Outer {}
// ===== file: classpath/lib/p/Holder.java =====
package p;

public class Holder {
    public Outer this$0;
}
// ===== file: classpath/lib/p/Other.java =====
package p;

public class Other {
    public String this$0;
}
// ===== file: p/Outer.java =====
package p;

public class Outer {
    int field;

    class Inner extends Holder {
//  ^^^^^ J05016 class-file-superclass
        int read() { return field; }
    }

    class Quiet extends Holder {
        int own() { return 1; }
    }

    class OtherType extends Other {
        int read() { return field; }
    }
}
