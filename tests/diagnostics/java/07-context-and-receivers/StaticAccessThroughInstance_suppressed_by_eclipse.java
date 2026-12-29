//! tests: J07007 suppressed-by-eclipse
//! tests: J32004 suppressed-by-eclipse
//! xlint: static,try,divzero
//! verdict: javac 27.0.1.1 accept h=c6d53bb7938f561e compiler.warn.static.not.qualified.by.type(-,kindname.variable)@10:13 compiler.warn.div.zero@11:20 compiler.warn.try.resource.not.referenced@17:28 compiler.warn.div.zero@18:24 compiler.warn.static.not.qualified.by.type(-,kindname.variable)@25:13 compiler.warn.static.not.qualified.by.type(-,kindname.variable)@30:13
class StaticAccessThroughInstance_suppressed_by_eclipse {
    static int total;

    @SuppressWarnings("static-access")
    int suppressedStaticAccess(int x) {
        this.total = 1;
        return x / 0;
        //         ^ J32002
    }

    @SuppressWarnings("resource")
    int suppressedResource(int x) throws Exception {
        try (AutoCloseable c = () -> {}) {
            return x / 0;
            //         ^ J32002
        }
    }

    @SuppressWarnings("Static-Access")
    void wrongCase() {
        this.total = 2;
        //~^ J07007
    }

    void unsuppressed() {
        this.total = 3;
        //~^ J07007
    }
}
