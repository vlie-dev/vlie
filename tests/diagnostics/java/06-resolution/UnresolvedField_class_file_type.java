//! tests: J06006 field-missing-from-class-file-type
//! verdict: javac 27.0.1.1 reject h=440e6409acb46e6d compiler.err.cant.resolve.location(compiler.misc.location.1,kindname.variable)@8:26 compiler.err.cant.resolve.location(compiler.misc.location.1,kindname.variable)@10:24
class Reader {
    Object source = null;
    String name = "";

    void read() {
        Object a = source.offset;
//~^ J06006 field-missing-from-class-file-type
        Object b = name.size;
//~^ J06006 field-missing-from-class-file-type
    }
}
