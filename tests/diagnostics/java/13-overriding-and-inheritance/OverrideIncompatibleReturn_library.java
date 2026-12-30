//! verdict: javac 27.0.1.1 reject h=b2d6b45bddd687d1 compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@3:19 compiler.err.override.static(compiler.misc.cant.implement,-)@4:24 compiler.err.override.weaker.access(compiler.misc.cant.implement,-)@5:19
abstract class Items extends java.util.ArrayList<String> {
    public Object get(int index) { return null; } //~ J13004 class-file-generic-return
    public static void clear() {} //~ J13029 class-file-instance-method
    protected int size() { return 0; } //~ J13005 class-file-weaker-access
}
