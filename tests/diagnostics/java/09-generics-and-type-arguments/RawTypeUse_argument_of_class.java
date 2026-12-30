//! tests: J09010 argument-of-class
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=89a9235775469eb0 compiler.warn.raw.class.use@12:30 compiler.warn.raw.class.use@20:16 compiler.warn.raw.class.use@22:21
import java.util.List;

abstract class Factory<T> {
    abstract Class<T> type();
}

class Job<A> {}

class Detail extends Factory<Job> {
//                           ^^^ J09010 argument-of-class
    Class<Job> type() {
        return Job.class;
    }

    Class<Job> field;
    Class<Job[]> arrays;
    List<Class<Job>> nested;
//             ^^^ J09010 argument-of-class
    Class<? extends Job> bounded;
//                  ^^^ J09010 argument-of-class

    void take(Class<Job> parameter) {
        Class<Job> local = parameter;
    }
}
