// Browsers do not tell an extension without translations which way theirs is written.
globalThis.ldmDirection = /^(?:ar|ckb|dv|fa|he|iw|ks|ps|sd|ug|ur|yi)\b/i.test(chrome.i18n.getUILanguage()) ? "rtl" : "ltr";
