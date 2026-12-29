package com.ccrstech.openandroiddex.launcher.phonelink.shell;

/**
 * Why a text did not go, in the wire's words. Android says it as a number
 * (SmsManager's RESULT_*); the newer ones, and the radio's own from 100 on, came
 * with Android 11, and an older phone says 1 for all of them. Whatever the
 * number, it is a no, and the phone's own app shows "Not sent" there too: one
 * number alone means that nobody can say.
 */
final class Reasons {

    private Reasons() {
    }

    /** {@code airplane}: the phone's airplane mode is on, which is what a person can do something about. */
    static String of(int result, boolean airplane) {
        switch (result) {
            case 2:     // RESULT_ERROR_RADIO_OFF
            case 9:     // RESULT_RADIO_NOT_AVAILABLE
            case 100:   // RESULT_RIL_RADIO_NOT_AVAILABLE
                return airplane ? "airplane" : "radio";
            case 4:     // RESULT_ERROR_NO_SERVICE
            case 17:    // RESULT_NETWORK_ERROR
            case 112:   // RESULT_RIL_NETWORK_ERR
            case 116:   // RESULT_RIL_NETWORK_NOT_READY
            case 135:   // RESULT_RIL_NO_NETWORK_FOUND
                return airplane ? "airplane" : "noservice";
            case 5:     // RESULT_ERROR_LIMIT_EXCEEDED
            case 106:   // RESULT_RIL_REQUEST_RATE_LIMITED
                return "limit";
            case 7:     // RESULT_ERROR_SHORT_CODE_NOT_ALLOWED
            case 8:     // RESULT_ERROR_SHORT_CODE_NEVER_ALLOWED
                return "short";
            case 120:   // RESULT_RIL_SIM_ABSENT
            case 128:   // RESULT_RIL_SUBSCRIPTION_NOT_AVAILABLE
            case 129:   // RESULT_RIL_SIM_ERROR
            case 130:   // RESULT_RIL_INVALID_SIM_STATE
            case 134:   // RESULT_RIL_NO_SUBSCRIPTION
                return "nosim";
            case 6:     // RESULT_ERROR_FDN_CHECK_FAILURE: the SIM allows a few numbers only
            case 10:    // RESULT_NETWORK_REJECT
            case 20:    // RESULT_OPERATION_NOT_ALLOWED
            case 29:    // RESULT_SMS_BLOCKED_DURING_EMERGENCY
            case 33:    // RESULT_USER_NOT_ALLOWED
            case 102:   // RESULT_RIL_NETWORK_REJECT
            case 117:   // RESULT_RIL_OPERATION_NOT_ALLOWED
            case 121:   // RESULT_RIL_SIMULTANEOUS_SMS_AND_CALL_NOT_ALLOWED
            case 122:   // RESULT_RIL_ACCESS_BARRED
            case 123:   // RESULT_RIL_BLOCKED_DUE_TO_CALL
                return "blocked";
            case 31:    // RESULT_REMOTE_EXCEPTION: the phone's own process went in the middle of it
                return Going.UNKNOWN;
            default:    // among them what the network answers where there is no credit, or no such number
                return airplane ? "airplane" : "notsent";
        }
    }
}
