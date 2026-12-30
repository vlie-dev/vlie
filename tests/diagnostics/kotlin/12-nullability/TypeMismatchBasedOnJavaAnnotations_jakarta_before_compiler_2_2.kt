//! language-version: 2.1
//! kotlin-compiler: 2.1.21
//! tests: K46001 platform-type
//! verdict: kotlinc 2.1.21 accept h=4c3d9b5e4e878841
// ===== file: jakarta/annotation/Nullable.java =====
package jakarta.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: a/Api.java =====
package a;

import jakarta.annotation.Nullable;

public class Api {
    @Nullable
    public String maybe() { return null; }
}

// ===== file: usage.kt =====
import a.Api

fun take(value: String) {}

fun argument(api: Api) = take(api.maybe())
fun receiver(api: Api): Int = api.maybe().length //~ K46001 platform-type
fun initializer(api: Api) {
    val value: String = api.maybe() //~ K46001 platform-type
}
