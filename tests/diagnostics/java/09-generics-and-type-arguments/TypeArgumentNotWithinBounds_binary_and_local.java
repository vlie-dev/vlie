//! verdict: javac 27.0.1.1 reject h=04ede68622f24d7b compiler.err.not.within.bounds@5:10 compiler.err.not.within.bounds@11:13
class Use {
    enum Choice {}
    Enum<Choice> valid;
    Enum<String> invalid;
    //~^ J09003 platform-class-bound

    void body() {
        class Box<T extends Number> {}
        Box<Integer> valid;
        Box<String> invalid;
        //~^ J09003 local-class-bound
    }
}
