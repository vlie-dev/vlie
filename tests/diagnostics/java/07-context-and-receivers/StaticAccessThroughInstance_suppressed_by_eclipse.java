//! xlint: static,try,divzero
//! verdict: javac 25.0.5 accept h=c6d53bb7938f561e compiler.warn.static.not.qualified.by.type(-,kindname.variable)@8:13 compiler.warn.div.zero@9:20 compiler.warn.try.resource.not.referenced@15:28 compiler.warn.div.zero@16:24 compiler.warn.static.not.qualified.by.type(-,kindname.variable)@23:13 compiler.warn.static.not.qualified.by.type(-,kindname.variable)@28:13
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
