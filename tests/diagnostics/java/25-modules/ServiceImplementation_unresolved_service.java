//! verdict: javac 27.0.1.1 reject h=ba0364ae98d90d37 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@11:15 compiler.err.service.implementation.doesnt.have.a.no.args.constructor@14:10 compiler.err.service.implementation.is.abstract@16:10
// ===== file: m/q/Args.java =====
package q; public class Args { public Args(int x) {} }
// ===== file: m/q/Abstract.java =====
package q; public abstract class Abstract {}
// ===== file: m/q/Good.java =====
package q; public class Good {}
// ===== file: m/module-info.java =====
// Any class counts as a subtype of `q.Gone`, which is reported itself.
module m {
    provides q.Gone with
    //~^ J06007 service-type-missing-from-existing-package
        q.Good,
        q.Args,
        //~^ J25030 implementation-of-an-unresolved-service
        q.Abstract;
        //~^ J25010 implementation-of-an-unresolved-service
}
