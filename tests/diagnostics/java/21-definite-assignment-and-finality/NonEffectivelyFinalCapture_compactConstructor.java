//! tests: J21007 compact-constructor-parameter-reassigned-before-capture
//! tests: J21010 compact-constructor-parameter-reassigned
//! tests: J21006 component-field-assigned-in-compact-constructor
//! verdict: javac 27.0.1.1 reject h=bb932b30cf130b5b compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@11:41 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.inner.cls,-)@14:25 compiler.err.try.with.resources.expr.effectively.final.var@34:18 compiler.err.cant.assign.val.to.var@45:17 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@54:40
class Capture {
    static void use(Object value) {}

    record Changed(int x) {
        Changed {
            x = 1;
            Runnable lambda = () -> use(x); //~ J21007
            Runnable anonymous = new Runnable() {
                public void run() {
                    use(x); //~ J21007
                }
            };
        }
    }

    record Kept(int x, AutoCloseable resource) {
        Kept {
            Runnable r = () -> use(x);
            try (resource) {
                use(x);
            } catch (Exception e) {
                use(e);
            }
        }
    }

    record Resource(AutoCloseable resource) {
        Resource {
            resource = null;
            try (resource) { //~ J21010
                use(1);
            } catch (Exception e) {
                use(e);
            }
        }
    }

    record Field(int x) {
        Field {
            x = 1;
            this.x = 2; //~ J21006
            Runnable r = () -> use(this.x);
        }
    }

    void run() {
        record Local(int x) {
            Local {
                x = 1;
                Runnable r = () -> use(x); //~ J21007
            }
        }
        use(new Local(1).x());
    }
}
