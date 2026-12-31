// The pages are files, and Cloudflare also sends them without encryption if somebody asks for them like that. A preview has another name than
// the website and stays where it is.
const {host} = new URL(document.querySelector('link[rel=canonical]').href);
if (location.protocol === 'http:' && location.host === host) location.protocol = 'https:';
