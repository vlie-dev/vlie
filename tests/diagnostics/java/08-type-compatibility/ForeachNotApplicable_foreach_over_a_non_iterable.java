//! tests: J08014 foreach-over-a-non-iterable
//! verdict: javac 27.0.1.1 reject h=4835993b8b16f0a8 compiler.err.foreach.not.applicable.to.type(compiler.misc.type.req.array.or.iterable,-)@5:23 compiler.err.foreach.not.applicable.to.type(compiler.misc.type.req.array.or.iterable,-)@8:25
class Report {
    void print(String text, Object any) {
        for (char c : text) {
//~^ J08014 foreach-over-a-non-iterable
        }
        for (Object o : any) {
//~^ J08014 foreach-over-a-non-iterable
        }
    }
}
