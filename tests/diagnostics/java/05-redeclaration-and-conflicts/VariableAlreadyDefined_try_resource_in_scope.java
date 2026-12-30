//! verdict: javac 27.0.1.1 reject h=fbe2e5d98d322a8f compiler.err.already.defined(-,kindname.variable)@5:17 compiler.err.already.defined(-,kindname.variable)@12:28 compiler.err.already.defined(-,kindname.variable)@18:57
class Resources {
    void inBody() throws Exception {
        try (AutoCloseable y = () -> { }) {
            int y = 2;
//              ^ J05005 local-redeclares-try-resource
        }
    }

    void namedAsLocal() throws Exception {
        int z = 0;
        try (AutoCloseable z = () -> { }) {
//                         ^ J05005 try-resource-named-as-a-local
        }
    }

    void twiceInOneList() throws Exception {
        try (AutoCloseable w = () -> { }; AutoCloseable w = () -> { }) {
//                                                      ^ J05005 try-resource-named-as-an-earlier-resource
        }
    }
}
