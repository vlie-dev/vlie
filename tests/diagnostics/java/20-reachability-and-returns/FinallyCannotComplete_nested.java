//! xlint: finally
//! verdict: javac 27.0.1.1 reject h=53bfd690584943d8 compiler.err.initializer.must.be.able.to.complete.normally@4:5 compiler.warn.finally.cannot.complete@7:5 compiler.warn.finally.cannot.complete@9:5 compiler.warn.finally.cannot.complete@11:5
class NestedInInitializer {
    { try { } finally { try { } finally { try { } finally {
    //~^ J20002 finally-throws
        throw new Error();
    }
    //~^ J20008 nested-abrupt-finally
    }
    //~^ J20008 nested-abrupt-finally
    }
    //~^ J20008 nested-abrupt-finally
    }
}
