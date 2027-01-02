// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A source of tests/fixtures/serialization-runtime.jar, compiled with
// `javac -g:none --release 8 *.java`. It has the names of the runtime of
// kotlinx.serialization that the compiler plugin asks for, and nothing else.
package kotlinx.serialization;

import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;

@Retention(RetentionPolicy.RUNTIME)
public @interface MetaSerializable {}
