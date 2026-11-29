# Cloudflare admin credentials and teardown

**Status:** proposed - waits for the maintainer.

Use a user-owned bootstrap token with API Tokens Write to create and
revoke deploy tokens. Keep the deploy token scoped to Workers Scripts
Write on one account. Cloudflare uses Worker permissions for its Durable
Objects. Use a 90-day expiry.

Keep the bootstrap credential in a separate entry in the same private
file. The installer selects deploy entries. A rotation uses the
bootstrap credential. If the admin revokes it, rotation requires a
fresh bootstrap credential. We dropped token administration permissions
on the deploy token because they extend beyond the target account. We
also dropped rolling the token value in place because it invalidates
the old value before the CLI can verify and save its replacement.

Require confirmation against the default Worker name or the name given
with `--name`. Use the standard Worker delete call. We dropped forced
deletion because other Workers can have bindings to the target.

## proposed - verify on the first real run

- Check account discovery with the unmodified Create Additional Tokens
  template. If account discovery is unavailable, set the account ID.
- Check the permission group name and scope returned by Cloudflare.
  Check that the deploy token can run install and manage the Worker
  with its Durable Objects.
- Check that the bootstrap token can revoke itself after deployment
  token verification. Check the reply for deletion of an old token that
  Cloudflare already revoked.
- Check that Worker deletion removes the Durable Object namespaces and
  their data on a throwaway account.
- Check the Workers setup during sign-up. The installer needs a
  workers.dev subdomain before it uploads a Worker.

Sources

- [Create tokens via API](https://developers.cloudflare.com/fundamentals/api/how-to/create-via-api/)
- [User token endpoints](https://developers.cloudflare.com/api/resources/user/subresources/tokens/)
- [List Accounts](https://developers.cloudflare.com/api/resources/accounts/methods/list/)
- [Durable Objects permissions](https://developers.cloudflare.com/workers/authorization/durable-objects/)
- [Delete Worker](https://developers.cloudflare.com/api/typescript/resources/workers/subresources/scripts/methods/delete/)
