using Windows.Security.Credentials.UI;

namespace MFA.Platform;

/// <summary>
/// The app-lock gate: Windows Hello, falling back to the account password.
/// </summary>
/// <remarks>
/// This is <c>mfa_core::platform::BiometricAuth</c> on Windows.
/// <see cref="UserConsentVerifier"/> covers face, fingerprint and the Hello
/// PIN, and ends at the account password if none of those is set up, so the
/// user always has a way in. That is the whole app lock; there is nothing of
/// ours behind it, the same conclusion as on Apple and Android.
/// </remarks>
internal static class WindowsHello
{
    internal enum Capability
    {
        /// <summary>Hello is set up: face, fingerprint or PIN.</summary>
        Available,

        /// <summary>The hardware is there but nothing is enrolled.</summary>
        NotEnrolled,

        /// <summary>No Hello at all; the app cannot lock.</summary>
        Unavailable,
    }

    internal enum Outcome
    {
        Succeeded,

        /// <summary>The user dismissed the prompt. Not a failure; do not nag.</summary>
        Cancelled,

        Failed,
    }

    internal static async Task<Capability> CheckAsync() =>
        await UserConsentVerifier.CheckAvailabilityAsync() switch
        {
            UserConsentVerifierAvailability.Available => Capability.Available,
            UserConsentVerifierAvailability.DeviceBusy => Capability.Available,
            UserConsentVerifierAvailability.NotConfiguredForUser => Capability.NotEnrolled,
            _ => Capability.Unavailable,
        };

    /// <summary>
    /// Re-authenticates before an action that hands over secret material:
    /// putting a secret on screen, or writing a backup (spec §4, question 10).
    /// </summary>
    /// <remarks>
    /// Succeeds without prompting when Hello cannot prompt at all — nothing
    /// enrolled, or no Hello on the machine — and that is deliberate rather
    /// than a hole. There is nothing to prompt with, and refusing would leave
    /// the user unable to export the backup file that is their only way of
    /// moving accounts to a new machine: locked out of their own data to
    /// protect it from them. The vault is no worse off either way, because the
    /// app lock cannot be enabled there for the same reason.
    /// <para>
    /// Deliberately not the same call as <see cref="AuthenticateAsync"/>: the
    /// app lock guards a whole session, this guards one action inside an
    /// unlocked one, and the two should be able to diverge.
    /// </para>
    /// </remarks>
    internal static async Task<Outcome> AuthorizeAsync(string reason) =>
        await CheckAsync() == Capability.Available
            ? await AuthenticateAsync(reason)
            : Outcome.Succeeded;

    /// <summary>Prompts the user. <paramref name="reason"/> is shown by Windows.</summary>
    internal static async Task<Outcome> AuthenticateAsync(string reason) =>
        await UserConsentVerifier.RequestVerificationAsync(reason) switch
        {
            UserConsentVerificationResult.Verified => Outcome.Succeeded,
            UserConsentVerificationResult.Canceled => Outcome.Cancelled,
            // DeviceNotPresent and NotConfiguredForUser are a failure to show,
            // not a cancel: the user did not choose this.
            _ => Outcome.Failed,
        };
}
