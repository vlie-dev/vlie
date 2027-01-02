// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package jlib;

public interface JavaSource<T> {
    T get();

    int plain();

    Integer boxed();
}
