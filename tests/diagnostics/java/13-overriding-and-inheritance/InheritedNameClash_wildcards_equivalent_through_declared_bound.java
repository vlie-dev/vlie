//! tests: J13023 wildcards-equivalent-through-declared-bound
//! verdict: javac 27.0.1.1 reject h=5c5ab7609cf3a816 compiler.err.name.clash.same.erasure.no.override@28:21
// Two parameterizations of one class are one parameter type when each
// contains the other's arguments, a wildcard read with its parameter's
// declared bound: `Job<?, ?>` and `Job<? extends Job, ? extends Run>` are
// one, since `J extends Job<J, R>` already lies below `Job`, so `apply`
// overrides (REQ-6892). `List<?>` and `List<? extends Number>` are not, so
// `wide` is a clash. jenkins's `JobGlobalBuildDiscarderStrategy.apply` is
// the shape.
import java.util.List;

class Strategies {
    abstract static class Run<J extends Job<J, R>, R extends Run<J, R>> {}

    abstract static class Job<J extends Job<J, R>, R extends Run<J, R>> {}

    static class Strategy {
        @SuppressWarnings("rawtypes")
        public void apply(Job<? extends Job, ? extends Run> job) {}

        public void wide(List<? extends Number> list) {}
    }

    static class Sub extends Strategy {
        @Override
        public void apply(Job<?, ?> job) {}

        public void wide(List<?> list) {}
//~^ J13023 wildcards-equivalent-through-declared-bound
    }
}
