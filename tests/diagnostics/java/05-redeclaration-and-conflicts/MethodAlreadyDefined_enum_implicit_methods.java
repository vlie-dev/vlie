//! verdict: javac 27.0.1.1 reject h=4c2f22820ad29624 compiler.err.already.defined(-,kindname.method)@5:25 compiler.err.already.defined(-,kindname.method)@10:27
enum Level {
    LOW;

    public static Level valueOf(String name) {
//                      ^ J05007 enum-declares-implicit-method
        return LOW;
    }

    public static Level[] values() {
//                        ^ J05007 enum-declares-implicit-method
        return new Level[0];
    }
}
