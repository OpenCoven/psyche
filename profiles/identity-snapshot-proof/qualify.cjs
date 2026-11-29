// Offline cross-repository conformance exercise. Only immutable test fixtures enter here.
'use strict';

const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');

const source = process.argv[2];
const { validateEmbodimentBindingFile } = require(join(source, 'validators/validate.js'));
const fixtures = join(source, 'tests/conformance/embodiment-bindings');
const snapshot = require('./snapshot.json');

// The verifier supplies these expectations separately from the presented binding.
const expectedBindingDigest = 'fae0263a1e9b6a47cad090c611cc0c9cda792b28e14a111960ba56694033aec7';

function verifiedFixture(name, signerKeyHash) {
    const paths = ['positive', 'bundles', 'ledgers'].map(folder => join(fixtures, folder, name));
    const violations = validateEmbodimentBindingFile(...paths);
    assert.deepEqual(violations, [], `producer rejected ${name}: ${JSON.stringify(violations)}`);
    const binding = JSON.parse(readFileSync(paths[0], 'utf8'));
    const key = Buffer.from(binding.authentication.publicKey, 'base64');
    assert.equal(binding.authentication.signerId, 'authority:oak');
    assert.equal(createHash('sha256').update(key).digest('hex'), signerKeyHash);
    return binding;
}

function correlate(record, binding) {
    if (record.familiar_id !== binding.familiar.familiarRootId ||
        record.principal_id !== binding.principal.authenticatedPrincipalId ||
        record.revision !== binding.familiar.lineagePosition ||
        record.declaration_digest !== `sha256:${binding.identityBundle.declarationDigest.value}` ||
        record.provenance.resolver_version !== binding.resolver.version ||
        record.resolved_at !== binding.resolutionSnapshot.resolvedAt) {
        return 'snapshot_field_mismatch';
    }
    if (binding.integrity.bindingDigest !== expectedBindingDigest ||
        binding.target.targetType !== 'psyche_delegated_execution' ||
        binding.target.targetId !== 'psyche-execution:delegated-001') {
        return 'binding_context_mismatch';
    }
    return 'snapshot_fields_correlated';
}

function check(name, record, binding, expected) {
    const observed = correlate(record, binding);
    assert.equal(observed, expected, name);
    console.log(`${name}: ${observed}`);
}

const delegated = verifiedFixture('11-psyche-delegated-execution.json',
    'fdc512f04d1b91aa06a18a7e6fc195827db4bba17f25568f9d329415d104e9b1');
const direct = verifiedFixture('08-direct-coven-session.json',
    '520bb014f94f48931e11126d3d28ba0cc2c34422c3fe55df9283891bd4730f59');
check('pinned_delegated_binding', snapshot, delegated, 'snapshot_fields_correlated');
check('valid_direct_session_substituted', snapshot, direct, 'binding_context_mismatch');

const changes = {
    familiar_id: 'familiar-root:other',
    principal_id: 'principal:other',
    revision: snapshot.revision + 1,
    declaration_digest: `sha256:${'0'.repeat(64)}`,
    provenance: { ...snapshot.provenance, resolver_version: '2.0.0' },
    resolved_at: '2026-09-03T09:00:01Z',
};
for (const [field, replacement] of Object.entries(changes)) {
    check(`changed_${field}`, { ...snapshot, [field]: replacement }, delegated, 'snapshot_field_mismatch');
}
