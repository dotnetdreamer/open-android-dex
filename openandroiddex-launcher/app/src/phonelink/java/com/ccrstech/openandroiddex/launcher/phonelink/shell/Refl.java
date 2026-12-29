package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;

/**
 * Android's hidden parts by name. This code is compiled against the public
 * android.jar and runs in a process started with app_process, which Android's
 * block on hidden calls leaves alone (as openandroiddex-wmd's Refl, which this
 * is the small sister of).
 */
final class Refl {

    private Refl() {
    }

    static Class<?> cls(String name) throws ClassNotFoundException {
        return Class.forName(name);
    }

    static Method method(Class<?> owner, String name, Class<?>... types) throws NoSuchMethodException {
        for (Class<?> c = owner; c != null; c = c.getSuperclass()) {
            try {
                Method m = c.getDeclaredMethod(name, types);
                m.setAccessible(true);
                return m;
            } catch (NoSuchMethodException next) {
                // the class above it
            }
        }
        throw new NoSuchMethodException(owner.getName() + "." + name);
    }

    static Object callStatic(Class<?> owner, String name, Class<?>[] types, Object... args) throws Exception {
        return invoke(method(owner, name, types), null, args);
    }

    static Object call(Object target, String name, Class<?>[] types, Object... args) throws Exception {
        return invoke(method(target.getClass(), name, types), target, args);
    }

    /** What the method itself threw, not the wrapping of the call by name. */
    static Object invoke(Method m, Object target, Object... args) throws Exception {
        try {
            return m.invoke(target, args);
        } catch (InvocationTargetException e) {
            Throwable c = e.getCause();
            if (c instanceof Exception) throw (Exception) c;
            throw new Exception(c);
        }
    }

    static Object make(Class<?> owner, Class<?>[] types, Object... args) throws Exception {
        Constructor<?> c = owner.getDeclaredConstructor(types);
        c.setAccessible(true);
        return c.newInstance(args);
    }

    static Object get(Object target, String name) throws Exception {
        return field(target.getClass(), name).get(target);
    }

    /** {@code owner}'s field on {@code target} (null: a static one). */
    static void set(Class<?> owner, Object target, String name, Object value) throws Exception {
        field(owner, name).set(target, value);
    }

    private static Field field(Class<?> owner, String name) throws NoSuchFieldException {
        for (Class<?> c = owner; c != null; c = c.getSuperclass()) {
            try {
                Field f = c.getDeclaredField(name);
                f.setAccessible(true);
                return f;
            } catch (NoSuchFieldException next) {
                // the class above it
            }
        }
        throw new NoSuchFieldException(owner.getName() + "." + name);
    }
}
