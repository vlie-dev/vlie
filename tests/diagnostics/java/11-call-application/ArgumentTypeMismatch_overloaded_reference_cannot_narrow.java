//! release: 17
//! tests: J11003 overloaded-reference-cannot-narrow
//! verdict: javac 27.0.1.1 reject h=0fa3f7dae5eb6eda compiler.err.prob.found.req(compiler.misc.infer.no.conforming.assignment.exists,-)@10:22
class Probe {
    interface Call<A, T, R> { R apply(A receiver, T arg); }
    static <T, R> R invoke(Call<Probe, T, R> call, T arg) { return null; }
    Long method(long value) { return value; }
    Long method(String value) { return 0L; }
    Long test(Double value) {
        return invoke(Probe::method, value); //~ J11003 overloaded-reference-cannot-narrow
    }
}
