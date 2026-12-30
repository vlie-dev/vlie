//! tests: J06005 lombok-loggers-locks-and-field-names-resolve
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9e8eea4410043c85
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/extern/java/Log.java =====
package lombok.extern.java;
public @interface Log { String topic() default ""; }
// ===== file: lombok/extern/slf4j/Slf4j.java =====
package lombok.extern.slf4j;
public @interface Slf4j { String topic() default ""; }
// ===== file: lombok/Synchronized.java =====
package lombok;
public @interface Synchronized { String value() default ""; }
// ===== file: lombok/experimental/FieldNameConstants.java =====
package lombok.experimental;
public @interface FieldNameConstants {
    lombok.AccessLevel level() default lombok.AccessLevel.PUBLIC;
    boolean asEnum() default false;
    String innerTypeName() default "";
    boolean onlyExplicitlyIncluded() default false;
}
// ===== file: lombok/experimental/StandardException.java =====
package lombok.experimental;
public @interface StandardException {}
// ===== file: org/slf4j/Logger.java =====
package org.slf4j;
public interface Logger { void info(String message); }
// ===== file: org/slf4j/LoggerFactory.java =====
package org.slf4j;
public class LoggerFactory { public static Logger getLogger(Class<?> c) { return null; } }
// ===== file: p/Logs.java =====
package p;

import lombok.extern.java.Log;

@Log
class Logs {
    void run() {
        log.info("x");
    }
}
// ===== file: p/Slf.java =====
package p;

import lombok.extern.slf4j.Slf4j;

@Slf4j
class Slf {
    static void run() {
        log.info("y");
    }
}
// ===== file: p/Names.java =====
package p;

import lombok.experimental.FieldNameConstants;

@FieldNameConstants
class Names {
    int alpha;
    String beta;
}
// ===== file: p/Failure.java =====
package p;

import lombok.experimental.StandardException;

@StandardException
class Failure extends Exception {}
// ===== file: p/Locked.java =====
package p;

import lombok.Synchronized;

class Locked {
    @Synchronized
    void a() {}

    Object lock() {
        return $lock;
    }
}
// ===== file: p/Use.java =====
package p;

class Use {
    static Exception run() {
        int length = Names.Fields.alpha.length() + Names.Fields.beta.length();
        return length > 0 ? new Failure("m", new Failure()) : new Failure(new Failure("n"));
    }
}
