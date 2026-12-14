package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

import java.util.List;

/**
 * The VirGL server's command line. Debian 12's Mesa 22.3 speaks vtest
 * protocol 2, which the shared one-process server refuses, so its desktop
 * stayed on the CPU (N55, Mali-G57, 2026-12-13).
 */
public class LinuxGpuVirglServerTest {
    private static final String SERVER = "/data/app/x/lib/arm64/libvirglserver.so";
    private static final String SOCKET = "/data/user/0/x/files/linux/tmp/.virgl_test";

    @Test
    public void debian12_getsAProcessPerApp() {
        assertEquals(List.of(SERVER, "--use-egl-surfaceless", "--use-gles", "--socket-path", SOCKET),
                LinuxGpu.virglServerCommand(SERVER, LinuxDistro.BOOKWORM, SOCKET));
    }

    @Test
    public void everyOtherGuest_sharesOneProcess() {
        for (LinuxDistro distro : LinuxDistro.values()) {
            if (distro == LinuxDistro.BOOKWORM) continue;
            assertEquals(distro.toString(),
                    List.of(SERVER, "--no-fork", "--multi-clients", "--use-egl-surfaceless", "--use-gles",
                            "--socket-path", SOCKET),
                    LinuxGpu.virglServerCommand(SERVER, distro, SOCKET));
        }
    }
}
