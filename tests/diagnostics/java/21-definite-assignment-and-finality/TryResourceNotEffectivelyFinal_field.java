//! verdict: javac 27.0.1.1 reject h=36693c88944c1ae1 compiler.err.try.with.resources.expr.effectively.final.var@7:14 compiler.err.try.with.resources.expr.effectively.final.var@8:18 compiler.err.try.with.resources.expr.effectively.final.var@9:19 compiler.err.try.with.resources.expr.effectively.final.var@10:20
class Holder {
    AutoCloseable field;
    static AutoCloseable shared;

    void open(Holder other) throws Exception {
        try (field) {} //~ J21010 field-resource
        try (this.field) {} //~ J21010 field-resource
        try (other.field) {} //~ J21010 field-resource
        try (Holder.shared) {} //~ J21010 field-resource
    }
}
