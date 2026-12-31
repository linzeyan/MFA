using System.Net;
using MFA.Sync;
using Xunit;

namespace MFA.Conformance;

/// <summary>
/// Which self-hosted addresses the Windows client will send its token to.
/// </summary>
public sealed class AddressRules
{
    [Theory]
    [InlineData("http://example.com")]
    [InlineData("HTTP://192.168.1.10:8787")]
    [InlineData("http://nas.local:8787")]
    [InlineData("http://localhost.example.com")]
    [InlineData("http://localhost@example.com")]
    [InlineData("http://128.0.0.1")]
    [InlineData("http://[fe80::1]:8787")]
    public async Task APlainHttpAddressElsewhereIsSentNothing(string location)
    {
        var transport = new Recorder();
        var provider = SelfHosted(location, transport);

        var fetch = await Assert.ThrowsAsync<SyncProblem>(() => provider.FetchAsync("mfa-sync.vault"));
        var put = await Assert.ThrowsAsync<SyncProblem>(() => provider.PutAsync("mfa-sync.vault", [1], null));

        Assert.Equal(Strings.Get("HttpNeedsTls"), fetch.Message);
        Assert.Equal(Strings.Get("HttpNeedsTls"), put.Message);
        Assert.Empty(transport.Requests);
    }

    [Theory]
    [InlineData("https://example.com")]
    [InlineData("https://192.168.1.10:8787/mfa/")]
    [InlineData("http://localhost:8787")]
    [InlineData("http://LocalHost")]
    [InlineData("http://127.0.0.1:8787")]
    [InlineData("http://127.200.3.4")]
    [InlineData("http://[::1]:8787")]
    public async Task HttpsAndThisComputerAreReached(string location)
    {
        var transport = new Recorder();

        Assert.Null(await SelfHosted(location, transport).FetchAsync("mfa-sync.vault"));
        Assert.Single(transport.Requests);
    }

    [Theory]
    [InlineData("")]
    [InlineData("example.com:8787")]
    [InlineData("ftp://example.com")]
    public async Task SomethingElseIsNotAnAddress(string location)
    {
        var transport = new Recorder();

        var problem = await Assert.ThrowsAsync<SyncProblem>(
            () => SelfHosted(location, transport).FetchAsync("mfa-sync.vault"));

        Assert.Equal(Strings.Format("HttpNotUrl", location), problem.Message);
        Assert.Empty(transport.Requests);
    }

    private static HttpProvider SelfHosted(string location, Recorder transport) =>
        new(HttpProvider.Flavour.SelfHosted, location, "token", new HttpClient(transport));

    private sealed class Recorder : HttpMessageHandler
    {
        internal List<Uri> Requests { get; } = [];

        protected override Task<HttpResponseMessage> SendAsync(
            HttpRequestMessage request, CancellationToken cancellationToken)
        {
            Requests.Add(request.RequestUri!);
            return Task.FromResult(new HttpResponseMessage(HttpStatusCode.NotFound));
        }
    }
}
