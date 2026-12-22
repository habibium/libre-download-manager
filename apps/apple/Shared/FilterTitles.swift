import LdmKit

extension DownloadFilter {
    var title: String {
        switch self {
        case .all: "All"
        case .active: "Active"
        case .finished: "Finished"
        }
    }

    var nothingFound: String {
        switch self {
        case .all: "No Downloads"
        case .active: "No Active Downloads"
        case .finished: "No Finished Downloads"
        }
    }
}
