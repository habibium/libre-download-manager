/**
 * Whether this is the permanent address of a file in a release. GitHub redirects it to a signed one
 * that works for an hour only and says nothing about the release, whose checksum the engine looks up.
 */
export function isReleaseFile(url) {
  return /^https:\/\/github\.com\/[^/?#]+\/[^/?#]+\/releases\/(?:latest\/)?download\/[^?#]+$/.test(url);
}
